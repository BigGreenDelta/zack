use super::{Receiver, State, ToastAct, TryRecvError, Tx, read};
use crate::document::edit::{Caret, Spot};
use crate::state::{Overlay, Screen};
use crate::sync::files::Session;
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{ClipboardContent, ClipboardImage, FileDialogOptions, TextEdit};
use serde_json::json;
use std::path::PathBuf;
use tokio::io::AsyncReadExt;
use tokio::sync::watch;
use zack_proto::{FILE_PART, FileAddOutput};

const OFFLINE: &str = "You are offline. Connect to attach a file.";
const FAILED: &str = "Could not upload the file. Check your connection and the file size.";
const FILE: &str = "Choose a nonempty file up to 50 MB.";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Field {
    Details,
    Comment,
    NewIssue,
    Page(Option<Spot>),
}

pub(super) enum Source {
    Path(PathBuf),
    Picture(ClipboardImage),
}

impl Source {
    async fn send(
        self,
        session: Session,
        progress: watch::Sender<u8>,
    ) -> Result<String, &'static str> {
        let mut file;
        let (name, size) = match &self {
            Self::Path(path) => {
                let name = path.file_name().and_then(|n| n.to_str()).ok_or(FILE)?;
                if !tokio::fs::metadata(path).await.is_ok_and(|m| m.is_file()) {
                    return Err(FILE);
                }
                let opened = tokio::fs::File::open(path).await.map_err(|_| FILE)?;
                let meta = opened.metadata().await.map_err(|_| FILE)?;
                if !meta.is_file() {
                    return Err(FILE);
                }
                file = Some(opened);
                (name, meta.len())
            }
            Self::Picture(p) => {
                file = None;
                ("Clipboard.png", p.png().len() as u64)
            }
        };
        if size == 0 || size > u64::from(read::FILE) {
            return Err(FILE);
        }
        let size = size as u32;
        let mut id = None;
        let mut offset = 0;
        let mut buffer = vec![0; FILE_PART as usize];
        loop {
            let n = FILE_PART.min(size - offset);
            let bytes = match &self {
                Self::Picture(p) => &p.png()[offset as usize..(offset + n) as usize],
                Self::Path(_) => {
                    let slice = &mut buffer[..n as usize];
                    file.as_mut()
                        .unwrap()
                        .read_exact(slice)
                        .await
                        .map_err(|_| FILE)?;
                    &*slice
                }
            };
            let mut input = match id {
                Some(id) => json!({"id":id,"offset":offset}),
                None => json!({"name":name}),
            };
            offset += n;
            input["last"] = (offset == size).into();
            input["data"] = STANDARD.encode(bytes).into();
            let result: FileAddOutput =
                session.call("file.add", input).await.map_err(|_| FAILED)?;
            if result.offset != offset
                || *id.get_or_insert(result.id) != result.id
                || result.markdown.is_some() != (offset == size)
            {
                return Err(FAILED);
            }
            if let Some(link) = result.markdown {
                let suffix = format!("](/api/v1/files/{})", result.id);
                let label = link
                    .strip_prefix('!')
                    .unwrap_or(&link)
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(&suffix))
                    .ok_or(FAILED)?;
                if label.contains(['[', ']']) || label.contains(char::is_control) {
                    return Err(FAILED);
                }
                return Ok(link);
            }
            progress.send_replace((100 * u64::from(offset) / u64::from(size)) as u8);
            crate::app::wake();
        }
    }
}

struct Destination {
    field: Field,
    parent: String,
    text: String,
    selection: (usize, usize),
}

impl Field {
    fn edit(self, s: &mut State) -> Option<&mut TextEdit> {
        match self {
            Self::Details => Some(&mut s.desc_edit),
            Self::Comment => Some(&mut s.comment),
            Self::NewIssue => Some(&mut s.draft.desc),
            Self::Page(Some(spot)) => s.wiki.ed.field(spot),
            _ => None,
        }
    }
    fn parent(self, s: &State) -> Option<String> {
        match self {
            Self::Details | Self::Comment => Some(s.db.issue(s.open.as_ref()?)?.lasting().into()),
            Self::NewIssue => matches!(s.ov, Some(Overlay::NewIssue)).then(String::new),
            Self::Page(_)
                if s.screen == Screen::Wiki && s.lost().is_none() && s.changed_page().is_none() =>
            {
                Some(format!("{}:{}", s.wiki.page, s.wiki.opened))
            }
            _ => None,
        }
    }
    fn destination(self, s: &mut State) -> Option<Destination> {
        let parent = self.parent(s)?;
        let field = if self == Self::Page(None) {
            let last = s.wiki.ed.doc.blocks.last()?;
            Self::Page(Some(s.wiki.ed.focus.unwrap_or_else(|| last.id.into())))
        } else {
            self
        };
        let end = self == Self::Page(None) && s.wiki.ed.focus.is_none();
        let edit = field.edit(s)?;
        let selection = if end {
            let n = edit.text.len();
            (n, n)
        } else {
            (edit.anchor, edit.focus)
        };
        Some(Destination {
            field,
            parent,
            text: edit.text.clone(),
            selection,
        })
    }
}

impl Destination {
    fn insert(self, s: &mut State, link: &str, tx: &mut Tx) -> bool {
        if self.field.parent(s).as_ref() != Some(&self.parent) {
            return false;
        }
        let Some(edit) = self.field.edit(s) else {
            return false;
        };
        let (anchor, focus) = self.selection;
        // Appending words while the upload runs is fine. Never overwrite new text.
        if !edit.text.starts_with(&self.text[..anchor.max(focus)]) {
            return false;
        }
        if let Field::Page(Some(spot)) = self.field {
            s.wiki.ed.place(Caret {
                spot,
                anchor,
                focus,
            });
            return s.wiki_paste(&ClipboardContent::new(link), tx);
        }
        edit.set_selection(anchor, focus);
        edit.insert(link);
        let key = match self.field {
            Field::Details => {
                edit.focused = true;
                "issue-desc"
            }
            Field::Comment => "comment",
            _ => "new-details",
        };
        tx.focus_when_shown(key, false);
        true
    }
}

pub(super) struct Upload {
    percent: u8,
    dest: Destination,
    progress: watch::Receiver<u8>,
    result: Receiver<Result<String, &'static str>>,
}

impl State {
    fn attach(&mut self, dest: Destination, source: Source) {
        if self.files.upload.is_some() {
            return self.warn("Finish or cancel the current upload first.", ToastAct::None);
        }
        let (send, progress) = watch::channel(0);
        let Some(result) = self
            .connection()
            .and_then(|c| c.start(move |session| source.send(session, send)))
        else {
            return self.warn(OFFLINE, ToastAct::None);
        };
        self.files.upload = Some(Upload {
            dest,
            progress,
            result,
            percent: 0,
        });
    }

    pub(crate) fn pick_file(&mut self, field: Field, tx: &mut Tx) {
        if self.connection().is_none() {
            return self.warn(OFFLINE, ToastAct::None);
        }
        let Some(dest) = field.destination(self) else {
            return;
        };
        let options = FileDialogOptions {
            title: "Attach a file".into(),
            ..Default::default()
        };
        tx.open_file(options, move |s: &mut State, result, _| match result {
            Ok(Some(path)) if dest.field.parent(s).as_ref() == Some(&dest.parent) => {
                s.attach(dest, Source::Path(path))
            }
            Err(_) => s.warn("Could not open the file chooser.", ToastAct::None),
            _ => {}
        });
    }

    pub(crate) fn drop_file(&mut self, field: Field, paths: &[PathBuf]) {
        let [path] = paths else {
            return self.warn("Drop one file at a time.", ToastAct::None);
        };
        if let Some(dest) = field.destination(self) {
            self.attach(dest, Source::Path(path.clone()));
        }
    }

    pub(crate) fn paste_picture(&mut self, field: Field, content: &ClipboardContent) -> bool {
        if !content.text().trim().is_empty() {
            return false;
        }
        let Some(picture) = content.image() else {
            return false;
        };
        if let Some(dest) = field.destination(self) {
            self.attach(dest, Source::Picture(picture.clone()));
        }
        true
    }

    pub(crate) fn cancel_upload(&mut self) {
        self.files.upload = None;
    }

    pub(crate) fn uploading(&self, field: Field) -> Option<u8> {
        let upload = self.files.upload.as_ref()?;
        let same = field == upload.dest.field
            || matches!((field, upload.dest.field), (Field::Page(_), Field::Page(_)));
        same.then_some(upload.percent)
    }

    pub(crate) fn poll_upload(&mut self, tx: &mut Tx) -> bool {
        let Some(mut upload) = self.files.upload.take() else {
            return false;
        };
        if self.connection().is_none() {
            self.warn(OFFLINE, ToastAct::None);
        } else if upload.dest.field.parent(self).as_ref() != Some(&upload.dest.parent) {
            self.say("Upload cancelled.", ToastAct::None);
        } else {
            match upload.result.try_recv() {
                Ok(Ok(link)) => {
                    if !upload.dest.insert(self, &link, tx) {
                        self.warn("The text changed. Attach the file again.", ToastAct::None);
                    }
                }
                Ok(Err(message)) => self.warn(message, ToastAct::None),
                Err(TryRecvError::Closed) => self.warn(FAILED, ToastAct::None),
                Err(TryRecvError::Empty) => {
                    let old = upload.percent;
                    upload.percent = *upload.progress.borrow_and_update();
                    let changed = old != upload.percent;
                    self.files.upload = Some(upload);
                    return changed;
                }
            }
        }
        true
    }
}
