//! Documents on their way into the wiki: dropped or chosen, read on this computer, looked at, and
//! then saved as pages with the file beside them.
use super::*;
use crate::papers::{self, Paper, Why};
use crate::sync::{Moved, Text};
use rune::FileDialogOptions;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use wiki::Did;
use zack_proto::{Id, original};

/// Nobody drops more than this on purpose.
const MOST: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub enum Add {
    /// The dialog for the wiki, or for a project.
    Open(Option<String>),
    /// Files from another program, for the wiki or a project.
    Files(Vec<PathBuf>, Option<String>),
    /// Look for files on this computer.
    Choose,
    /// Not this one.
    Leave(u64),
    Private,
    Save,
    /// Fetch the original of a page and open it.
    Original(Id),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Reading,
    Ready(Box<Paper>),
    /// On its way to the server, for the page with this ID.
    Going(Id, Box<Paper>),
    /// Not a page, and why. Adding again tries it again when there is a paper.
    Failed(String, Option<Box<Paper>>),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub stage: Stage,
}
type Heard = (u64, Result<Paper, Why>);

pub struct Adding {
    pub items: Vec<Item>,
    /// The project the pages belong to.
    pub project: Option<String>,
    /// Closed until somebody says that the team may read it.
    pub private: bool,
    /// Something is dragged over the place that would take it.
    pub over: bool,
    /// Pages of this round that are saved, by their key.
    done: Vec<(String, Text)>,
    tell: mpsc::Sender<Heard>,
    heard: mpsc::Receiver<Heard>,
    /// A file that was asked for and is here now.
    fetched: Option<PathBuf>,
}
impl Default for Adding {
    fn default() -> Self {
        let (tell, heard) = mpsc::channel();
        Self {
            items: vec![],
            project: None,
            private: true,
            over: false,
            done: vec![],
            tell,
            heard,
            fetched: None,
        }
    }
}
impl Adding {
    pub fn ready(&self) -> usize {
        let ready = |i: &&Item| matches!(i.stage, Stage::Ready(_) | Stage::Failed(_, Some(_)));
        self.items.iter().filter(ready).count()
    }
    pub fn going(&self) -> bool {
        let going = |i: &Item| matches!(i.stage, Stage::Going(..));
        self.items.iter().any(going)
    }
}

/// A web page or a table could do something when it opens. It is only shown in its folder.
fn opens(path: &Path) -> bool {
    let end = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    [
        "pdf", "docx", "odt", "rtf", "txt", "md", "pptx", "odp", "epub", "png", "jpg", "jpeg",
        "gif", "webp", "mp4", "webm", "mov",
    ]
    .contains(&&*end.to_ascii_lowercase())
}

impl State {
    pub(super) fn add_with(&mut self, add: &Add, tx: &mut Tx) {
        if !matches!(add, Add::Choose) {
            return;
        }
        let ends: Vec<&str> = original::endings().collect();
        let options = FileDialogOptions::new().filter("Documents", &ends);
        tx.open_files(options, |s: &mut Self, chosen, _| match chosen {
            Ok(Some(files)) => {
                let project = s.adding.project.clone();
                s.apply(Act::Adding(Add::Files(files, project)));
            }
            Ok(None) => {}
            Err(e) => s.warn(format!("No files chosen. {}", e.0), ToastAct::None),
        });
    }

    pub(super) fn add(&mut self, add: Add) {
        match add {
            Add::Open(project) => {
                self.add_open(project);
            }
            Add::Files(files, project) => self.add_files(files, project),
            Add::Choose => {}
            Add::Leave(id) => {
                let gone = |i: &Item| i.id == id && !matches!(i.stage, Stage::Going(..));
                self.adding.items.retain(|i| !gone(i));
            }
            Add::Private => self.adding.private ^= true,
            Add::Save => self.add_save(),
            Add::Original(page) => match &self.live {
                Some(live) if !self.offline => {
                    live.fetch_file(page);
                    self.say("Fetching the file…", ToastAct::None);
                }
                Some(_) => self.warn("Offline. The file is on the server.", ToastAct::None),
                None => self.say("The sample data has no files", ToastAct::None),
            },
        }
    }
    /// False when nobody can add documents here.
    fn add_open(&mut self, project: Option<String>) -> bool {
        self.adding.over = false;
        if self.needs_proof() {
            self.warn("Only a person can add files", ToastAct::None);
            return false;
        }
        if !matches!(self.ov, Some(Overlay::Adding)) {
            if !self.adding.going() {
                self.adding = Adding::default();
                self.adding.project = project;
            }
            self.ov = Some(Overlay::Adding);
        }
        true
    }
    fn add_files(&mut self, files: Vec<PathBuf>, project: Option<String>) {
        if files.is_empty() || !self.add_open(project) {
            return;
        }
        let mut read = vec![];
        for path in files {
            if self.adding.items.len() == MOST {
                self.warn(format!("{MOST} files at once are enough"), ToastAct::None);
                break;
            }
            self.ids += 1;
            let name = path.file_name().unwrap_or_default();
            self.adding.items.push(Item {
                id: self.ids,
                name: name.to_string_lossy().into_owned(),
                stage: Stage::Reading,
            });
            read.push((self.ids, path));
        }
        let tell = self.adding.tell.clone();
        // One after the other: fifty readers at once would take the whole computer.
        std::thread::spawn(move || {
            for (id, path) in read {
                if tell.send((id, papers::read(&path))).is_err() {
                    return;
                }
                crate::app::wake();
            }
        });
    }
    fn add_save(&mut self) {
        let Some(live) = &self.live else {
            // The sample has no server. The page is there, its file is not.
            let items = std::mem::take(&mut self.adding.items);
            for i in items {
                if let Stage::Ready(mut paper) = i.stage {
                    paper.bytes = None;
                    self.add_page(Id::new_v4(), &paper);
                }
            }
            return self.add_done();
        };
        if self.offline {
            let why = "Offline. Files need the server, so add them when you are back.";
            return self.warn(why, ToastAct::None);
        }
        for i in &mut self.adding.items {
            let paper = match &i.stage {
                Stage::Ready(p) | Stage::Failed(_, Some(p)) => p.clone(),
                _ => continue,
            };
            let page = Id::new_v4();
            if let Some(bytes) = &paper.bytes {
                live.keep_file(page, paper.name.clone(), bytes.clone());
            }
            i.stage = Stage::Going(page, paper);
        }
        // What has no file to send is a page at once.
        let bare = |i: &Item| match &i.stage {
            Stage::Going(page, p) if p.bytes.is_none() => Some(*page),
            _ => None,
        };
        let bare: Vec<Id> = self.adding.items.iter().filter_map(bare).collect();
        for page in bare {
            self.file_moved(page, Moved::Kept(Ok(())));
        }
    }
    /// The server has the file, or a file from there is here.
    pub(super) fn file_moved(&mut self, page: Id, moved: Moved) {
        let kept = match moved {
            Moved::Fetched(Ok(path)) => return self.adding.fetched = Some(path),
            Moved::Fetched(Err(why)) => return self.warn(why, ToastAct::None),
            Moved::Kept(kept) => kept,
            // Those belong to a question.
            Moved::Hung(_) | Moved::Seen(_) => return,
        };
        let here = |i: &Item| matches!(&i.stage, Stage::Going(id, _) if *id == page);
        let Some(at) = self.adding.items.iter().position(here) else {
            return;
        };
        let Stage::Going(_, paper) = self.adding.items[at].stage.clone() else {
            return;
        };
        match kept {
            Ok(()) => {
                self.adding.items.remove(at);
                self.add_page(page, &paper);
            }
            Err(why) => {
                self.adding.items[at].stage = Stage::Failed(why, Some(paper));
                // The dialog was closed in the meantime.
                if !matches!(self.dialog(), Some(Overlay::Adding)) && self.free() {
                    self.ov = Some(Overlay::Adding);
                }
            }
        }
        if !self.adding.going() {
            self.add_done();
        }
    }
    fn add_page(&mut self, page: Id, paper: &Paper) {
        let mut parts = paper.pages(page).into_iter();
        let (private, project) = (self.adding.private, self.adding.project.clone());
        let mut above: Option<String> = None;
        for (n, md) in parts.by_ref().enumerate() {
            let title = match n {
                0 => paper.title.clone(),
                n => format!("{}, {}", paper.title, n + 1),
            };
            let id = if n == 0 { page } else { Id::new_v4() };
            let project = project.as_deref();
            let slug = self.page_from(id, above.as_deref(), &title, md.clone(), private, project);
            let key = self.db.page(&slug).map(|p| p.key().to_string());
            self.adding
                .done
                .push((key.unwrap_or_default(), Text { title, md }));
            above.get_or_insert(slug);
        }
    }
    /// Everything that could be a page is one. What could not stays in the dialog.
    fn add_done(&mut self) {
        let done = std::mem::take(&mut self.adding.done);
        let Some((first, text)) = done.first().cloned() else {
            return;
        };
        let papers = done.iter().filter(|d| !d.1.title.is_empty()).count();
        let below = |key: &str| {
            let p = self.db.page_by(key);
            p.is_some_and(|p| p.parent.is_some())
        };
        let papers = papers - done.iter().filter(|d| below(&d.0)).count();
        let what = match papers {
            1 => text.title.clone(),
            n => format!("{n} documents"),
        };
        let who = match self.adding.private {
            true => "Only you see it.",
            false => "The team sees it.",
        };
        self.page_step(Did::Added(done), format!("{what} added. {who}"));
        if !self.adding.items.is_empty() {
            return;
        }
        if matches!(self.ov, Some(Overlay::Adding)) {
            self.ov = None;
        }
        // Somebody who went elsewhere in the meantime is not pulled away.
        let on_project = self.adding.project.is_some();
        if papers == 1
            && self.ov.is_none()
            && self.screen == Screen::Wiki
            && !on_project
            && let Some(slug) = self.db.page_by(&first).map(|p| p.id.clone())
        {
            self.act(Act::OpenPage(slug));
            self.wiki_sync();
        }
    }
    /// What the readers found since the last look.
    pub(super) fn hear_files(&mut self, tx: &mut Tx) -> bool {
        let mut heard = false;
        while let Ok((id, read)) = self.adding.heard.try_recv() {
            heard = true;
            // It may have been taken off the list while it was read.
            if let Some(i) = self.adding.items.iter_mut().find(|i| i.id == id) {
                i.stage = match read {
                    Ok(p) => Stage::Ready(p.into()),
                    Err(why) => Stage::Failed(why.text().into(), None),
                };
            }
        }
        if let Some(path) = self.adding.fetched.take() {
            heard = true;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.say(format!("{name} is in your downloads"), ToastAct::None);
            let shown = match opens(&path) {
                true => tx.open_path(&path),
                false => tx.reveal_path(&path),
            };
            if let Err(e) = shown {
                tracing::warn!("file not opened: {e:?}");
            }
        }
        if heard {
            tx.instant();
        }
        heard
    }
}
