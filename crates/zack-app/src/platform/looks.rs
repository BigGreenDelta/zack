//! Notices when somebody saves a look, an editor or a coding agent, and shows it at once.
use crate::look::picture::Picture;
use crate::state::{State, ToastAct};
use rune::{FileDialogOptions, Tx};
use rune_fs_watch::{RecursiveMode, Watcher};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Editors write in several steps. This long after the last one the file is read.
const CALM: f64 = 0.12;

#[derive(Default)]
pub struct Looks {
    watcher: Option<Watcher>,
    tried: bool,
    moved: Arc<AtomicBool>,
    due: Option<f64>,
    /// A picture on its way from the thread that makes it small.
    picture: Arc<Mutex<Option<Result<Picture, String>>>>,
}

/// Runs after every poll. True if anything looks different.
pub(super) fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if !std::mem::replace(&mut s.shell.looks.tried, true) {
        start(s);
    }
    let came = s.shell.looks.picture.lock();
    let came = came.unwrap_or_else(PoisonError::into_inner).take();
    let new = came.is_some();
    if let Some(p) = came {
        s.picture_came(p);
    }
    let l = &mut s.shell.looks;
    if l.moved.swap(false, Relaxed) {
        l.due = Some(now + CALM);
        tx.wake_after(Duration::from_secs_f64(CALM));
    }
    if l.due.is_none_or(|due| due > now) {
        return new;
    }
    l.due = None;
    s.looks_changed() | new
}

/// Without a folder of its own, in pictures and tests, there is nothing to watch.
fn start(s: &mut State) {
    let Some(dir) = s.looks.dir() else { return };
    let moved = s.shell.looks.moved.clone();
    let watching = std::fs::create_dir_all(dir)
        .map_err(rune_fs_watch::Error::Io)
        .and_then(|()| {
            let mut w = Watcher::new(move |_| {
                moved.store(true, Relaxed);
                crate::app::wake();
            })?;
            w.watch(dir, RecursiveMode::NonRecursive)?;
            Ok(w)
        });
    match watching {
        Ok(w) => s.shell.looks.watcher = Some(w),
        Err(e) => tracing::warn!("saved looks show after a restart only: {e}"),
    }
}

impl State {
    /// Asks the system for a file. The picture is copied and made small beside the drawing.
    pub(crate) fn choose_picture(&mut self, tx: &mut Tx) {
        let kinds = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];
        let ask = FileDialogOptions::new().filter("Pictures", &kinds);
        tx.open_file(ask, |s: &mut State, answer, _| match answer {
            Ok(Some(path)) => {
                let place = s.shell.looks.picture.clone();
                std::thread::spawn(move || {
                    let made = Picture::take(&path);
                    *place.lock().unwrap_or_else(PoisonError::into_inner) = Some(made);
                    crate::app::wake();
                });
            }
            Ok(None) => {}
            Err(e) => s.say(format!("No file can be chosen here: {e}"), ToastAct::None),
        });
    }
}
