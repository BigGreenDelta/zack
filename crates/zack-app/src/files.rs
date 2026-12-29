//! Attachments are separate from both Markdown and the offline replica.
mod read;
#[cfg(test)]
mod tests;
mod upload;

use crate::state::{State, ToastAct};
use crate::sync::files::{Connection, TransferError};
use rune::{Pixels, Tx};
use std::collections::HashMap;
use std::path::PathBuf;
use tokio::sync::oneshot::{Receiver, error::TryRecvError};
pub(crate) use upload::Field;
use zack_proto::Id;

pub(crate) struct Preview {
    pub name: String,
    pub size: u32,
    pub picture: Option<Picture>,
    pub note: Option<&'static str>,
}

impl Preview {
    pub fn can_save(&self) -> bool {
        self.size <= read::FILE
    }
}

#[derive(Clone)]
pub(crate) struct Picture {
    pub pixels: Pixels,
    pub width: u32,
}

#[derive(Default)]
pub(crate) struct Files {
    pub previews: HashMap<Id, Preview>,
    pub large: Option<Id>,
    pub save: Option<(Id, PathBuf)>,
    shown: HashMap<String, Id>,
    cache: HashMap<Id, read::Cached>,
    checked: HashMap<Id, f64>,
    loading: Option<(Id, Receiver<Option<Loaded>>)>,
    saving: Option<(Id, Receiver<Saved>)>,
    upload: Option<upload::Upload>,
}

enum Loaded {
    Checked,
    New(Preview, Option<read::Cached>),
}
type Saved = Result<(), TransferError>;

impl Files {
    pub fn visible(&mut self, key: &str, id: Id, on: bool) {
        if on {
            self.shown.insert(key.into(), id);
        } else {
            self.shown.remove(key);
        }
        crate::app::wake();
    }

    /// A new projection may mean a different audience, even if the link is unchanged.
    pub fn recheck(&mut self) {
        self.checked.clear();
    }

    /// A lock can wait for a draft. Only a full workspace close unmounts its rows.
    pub fn reset(&mut self) {
        *self = Self {
            shown: std::mem::take(&mut self.shown),
            ..Self::default()
        };
    }

    fn invalidate(&mut self) {
        self.previews.clear();
        self.cache.clear();
        self.loading = None;
        self.checked.clear();
        self.large = None;
    }

    fn complete(&mut self, id: Id, answer: Option<Loaded>) {
        if matches!(answer, Some(Loaded::Checked)) {
            return;
        }
        self.cache.remove(&id);
        self.previews.remove(&id);
        let Some(Loaded::New(mut preview, cached)) = answer else {
            if self.large == Some(id) {
                self.large = None;
            }
            return;
        };
        if let Some(file) = cached {
            while self.cache.values().map(|f| f.size).sum::<u32>() + file.size > 32 * 1024 * 1024
                || self.cache.len() >= 16
            {
                let key = *self.cache.keys().next().unwrap();
                self.cache.remove(&key);
            }
            self.cache.insert(id, file);
        }
        // Keep at most 24 megapixels between visible pictures. One more
        // bounded picture can be in flight on the decoder thread.
        if self
            .previews
            .values()
            .chain([&preview])
            .filter_map(|p| p.picture.as_ref())
            .map(|p| {
                let (w, h) = p.pixels.size();
                u64::from(w) * u64::from(h)
            })
            .sum::<u64>()
            > 24_000_000
        {
            preview.picture = None;
            preview.note = Some("Preview limit reached");
        }
        if preview.picture.is_none() && self.large == Some(id) {
            self.large = None;
        }
        self.previews.insert(id, preview);
    }

    fn poll(&mut self, connection: &Connection, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some((id, rx)) = self.loading.as_mut() {
            let id = *id;
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                result => {
                    self.loading = None;
                    self.checked.insert(id, now);
                    self.complete(id, result.ok().flatten());
                    changed = true;
                }
            }
        }
        let shown = |id: &Id| self.large == Some(*id) || self.shown.values().any(|v| v == id);
        self.previews.retain(|id, _| shown(id));
        self.checked.retain(|id, _| shown(id));
        if self.loading.is_none()
            && let Some(id) = self
                .shown
                .values()
                .chain(&self.large)
                .find(|id| self.checked.get(id).is_none_or(|at| now - at >= 20.0))
                .copied()
        {
            let resident = self
                .previews
                .get(&id)
                .filter(|p| p.picture.is_some())
                .map(|p| p.size);
            let cached = if resident.is_some() {
                None
            } else {
                self.cache.remove(&id)
            };
            if let Some(rx) =
                connection.start(move |session| read::load(session, id, cached, resident))
            {
                self.loading = Some((id, rx));
            } else {
                self.invalidate();
                tx.wake_at(now + 1.0);
                return true;
            }
        }
        if let Some(due) = self.checked.values().copied().min_by(f64::total_cmp) {
            tx.wake_at((due + 20.0).max(now + 1.0));
        }
        changed
    }
}

impl State {
    pub(crate) fn connection(&self) -> Option<&Connection> {
        if self.offline
            || self.unconfirmed
            || !self.current
            || self.locked.is_some()
            || self.closing.is_some()
            || self.welcome.is_some()
        {
            return None;
        }
        self.live.as_ref()?.files.as_ref()
    }

    pub(crate) fn poll_files(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.live.is_none() {
            return false;
        }
        if self.connection().is_none() {
            let changed = !self.files.previews.is_empty() || self.files.saving.is_some();
            self.files.invalidate();
            self.files.save = None;
            self.files.saving = None;
            return changed;
        }
        let mut files = std::mem::take(&mut self.files);
        let connection = self.connection().unwrap();
        let mut changed = files.poll(connection, now, tx);
        if files.saving.is_none()
            && let Some((id, path)) = files.save.take()
        {
            files.saving = connection
                .start(move |session| read::save(session, id, path))
                .map(|rx| (id, rx));
        }
        if let Some((id, rx)) = files.saving.as_mut() {
            let id = *id;
            let result = rx.try_recv();
            if !matches!(result, Err(TryRecvError::Empty)) {
                changed = true;
                files.saving = None;
                match result.unwrap_or(Err(TransferError::Interrupted)) {
                    Ok(()) => self.say("File saved.", ToastAct::None),
                    Err(TransferError::Refused) => {
                        files.loading.take_if(|(key, _)| *key == id);
                        files.complete(id, None);
                        self.warn("You no longer have access to this file.", ToastAct::None);
                    }
                    Err(TransferError::Destination) => self.warn(
                        "Choose a new file in a folder you can write to.",
                        ToastAct::None,
                    ),
                    Err(TransferError::Interrupted) => {
                        self.warn("The download stopped.", ToastAct::None)
                    }
                }
            }
        }
        self.files = files;
        changed
    }
}
