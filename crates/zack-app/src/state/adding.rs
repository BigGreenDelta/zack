//! Documents on their way into the wiki: dropped or chosen, read on this computer, looked at, and
//! then saved as pages with the file beside them.
use super::*;
use crate::meetings::{self, Said};
use crate::papers::{self, Paper};
use crate::sync::{Moved, Text};
use rune::FileDialogOptions;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use wiki::Did;
use zack_i18n::worded;
use zack_proto::{Id, original};
use zack_speech::{Engine, Stop, audio};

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
    /// Fetch a file that a text from version 1 links to.
    Old(Id),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Reading,
    /// A recording that waits for the speech model.
    Waits(PathBuf),
    /// A recording is being written down, and how far that is, 0 to 1.
    Hearing(f32),
    Ready(Box<Paper>),
    /// On its way to the server, for whom it was when somebody said so.
    Going(To, Box<Paper>),
    /// Not a page, and why. Adding again tries it again when there is a paper.
    Failed(String, Option<Box<Paper>>),
}
/// Where the pages of a document go. Whatever is switched afterwards is for the next one.
#[derive(Clone, Debug, PartialEq)]
pub struct To {
    pub private: bool,
    pub project: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Item {
    pub id: u64,
    /// The page it becomes. Another try sends the same file for the same page.
    pub page: Id,
    pub name: String,
    pub stage: Stage,
    /// Ends the work on it.
    pub stop: Stop,
}
/// What a reader says about the file with this number.
#[derive(Debug)]
pub enum Heard {
    Read(Result<Paper, String>),
    Waits(PathBuf),
    Far(f32),
}
impl PartialEq for Item {
    fn eq(&self, o: &Self) -> bool {
        (self.id, &self.stage) == (o.id, &o.stage)
    }
}

pub struct Adding {
    pub items: Vec<Item>,
    /// The project the pages belong to.
    pub project: Option<String>,
    /// Closed until somebody says that the team may read it.
    pub private: bool,
    /// Something is dragged over the place that would take it.
    pub over: bool,
    /// Pages of this round that are saved, by their key, and whether some are private and some are not.
    done: Vec<(String, Text)>,
    seen: [bool; 2],
    /// Something is finished or went wrong that nobody has seen yet.
    news: bool,
    tell: mpsc::Sender<(u64, Heard)>,
    heard: mpsc::Receiver<(u64, Heard)>,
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
            seen: [false; 2],
            news: false,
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
    /// What a reader found, for tests.
    #[cfg(test)]
    pub fn finish(&self, id: u64, paper: Paper) {
        self.tell.send((id, Heard::Read(Ok(paper)))).unwrap();
    }
    /// Recordings that nobody can write down yet.
    pub fn waits(&self) -> bool {
        let waits = |i: &Item| matches!(i.stage, Stage::Waits(_));
        self.items.iter().any(waits)
    }
    /// Work that goes on without the dialog.
    fn busy(&self) -> bool {
        let hears = |i: &Item| matches!(i.stage, Stage::Hearing(_));
        self.going() || self.waits() || self.items.iter().any(hears)
    }
    /// Recordings that are written down and in no page yet. That took long, so nothing but a person
    /// throws them away.
    pub(super) fn written(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| match &i.stage {
            Stage::Ready(p) | Stage::Failed(_, Some(p)) => p.bytes.is_none(),
            _ => false,
        })
    }
    pub fn going(&self) -> bool {
        let going = |i: &Item| matches!(i.stage, Stage::Going(..));
        self.items.iter().any(going)
    }
}

impl Drop for Adding {
    /// Nobody wants to know any more what is in them.
    fn drop(&mut self) {
        self.items.iter().for_each(|i| i.stop.cancel());
    }
}

/// Writes a recording down as a page. The sound itself stays where it is.
fn recording(
    path: &Path,
    dir: &Path,
    engine: &mut Option<Engine>,
    stop: &Stop,
    far: &dyn Fn(f32),
) -> Result<Paper, String> {
    let said = |e: zack_speech::Fail| worded(&e.to_string()).into_owned();
    // Reading it is quick beside listening to it.
    let wave = audio::read(path, stop, &|x| far(x * 0.05)).map_err(said)?;
    let engine = match engine {
        Some(e) => e,
        none => none.insert(Engine::open(dir).map_err(said)?),
    };
    let turns = engine.write_down(&wave, dir, stop, &|x| far(0.05 + x * 0.95));
    let turns: Vec<Said> = turns
        .map_err(said)?
        .into_iter()
        .map(|t| Said {
            who: t
                .who
                .map(|n| t!("voice.speaker", n = n))
                .unwrap_or_default(),
            at: Some(t.at),
            words: t.words,
        })
        .collect();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let long = meetings::time((wave.len() / zack_speech::RATE) as u32);
    let day = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let day = day.map(|d| chrono::DateTime::<chrono::Local>::from(d).format(", %Y-%m-%d"));
    let day = day.map(|d| d.to_string()).unwrap_or_default();
    let file = meetings::escaped(&name);
    let head = t!(
        "voice.written_down_from",
        file = file,
        day = day,
        long = long
    );
    Ok(papers::written(
        &name,
        format!("{head}\n\n{}", meetings::page(&turns)),
    ))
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
        let ends: Vec<&str> = original::endings().chain(audio::KINDS).collect();
        let options = FileDialogOptions::new().filter(t!("voice.documents_name"), &ends);
        tx.open_files(options, |s: &mut Self, chosen, _| match chosen {
            Ok(Some(files)) => {
                let project = s.adding.project.clone();
                s.apply(Act::Adding(Add::Files(files, project)));
            }
            Ok(None) => {}
            Err(e) => s.warn(t!("voice.no_files_chosen", why = e.0), ToastAct::None),
        });
    }

    pub(super) fn add(&mut self, add: Add) {
        match add {
            Add::Open(project) => {
                self.add_open(project);
            }
            Add::Files(files, project) => self.take_files(files, project),
            Add::Choose => {}
            Add::Leave(id) => {
                let gone = |i: &Item| i.id == id && !matches!(i.stage, Stage::Going(..));
                let left = self.adding.items.iter().filter(|i| gone(i));
                left.for_each(|i| i.stop.cancel());
                self.adding.items.retain(|i| !gone(i));
            }
            Add::Private => self.adding.private ^= true,
            Add::Save => self.add_save(),
            Add::Original(id) | Add::Old(id) => match &self.live {
                Some(live) if !self.offline => {
                    match add {
                        Add::Old(_) => live.fetch_old(id),
                        _ => live.fetch_file(id),
                    }
                    self.say(t!("voice.fetching"), ToastAct::None);
                }
                Some(_) => self.warn(t!("voice.offline_file"), ToastAct::None),
                None => self.say(t!("voice.sample_has_no_files"), ToastAct::None),
            },
        }
    }
    /// False when nobody can add documents here.
    fn add_open(&mut self, project: Option<String>) -> bool {
        self.adding.over = false;
        if self.needs_proof() {
            self.warn(t!("voice.only_a_person"), ToastAct::None);
            return false;
        }
        if matches!(self.ov, Some(Overlay::Adding)) {
            return true;
        }
        self.ov = Some(Overlay::Adding);
        if !self.adding.busy() && self.adding.written().next().is_none() {
            self.adding = Adding::default();
            self.adding.project = project;
        } else if self.adding.project != project {
            // One list has one place. The person sees which one it is.
            let first = self
                .adding
                .project
                .as_deref()
                .and_then(|p| self.db.project(p));
            let why = match first {
                Some(p) => t!("voice.first_finish", name = p.name),
                None => t!("voice.first_finish_the_wiki").to_owned(),
            };
            self.warn(why, ToastAct::None);
            return false;
        }
        true
    }
    fn take_files(&mut self, files: Vec<PathBuf>, project: Option<String>) {
        if files.is_empty() || !self.add_open(project) {
            return;
        }
        let mut read = vec![];
        for path in files {
            if self.adding.items.len() == MOST {
                self.warn(t!("voice.enough_files", n = MOST), ToastAct::None);
                break;
            }
            self.ids += 1;
            let name = path.file_name().unwrap_or_default();
            self.adding.items.push(Item {
                id: self.ids,
                page: Id::new_v4(),
                name: name.to_string_lossy().into_owned(),
                stage: Stage::Reading,
                stop: Stop::new(),
            });
            read.push((self.ids, path));
        }
        self.read_files(read);
    }
    /// The speech model is here now.
    pub(super) fn write_recordings(&mut self) {
        let mut read = vec![];
        for i in &mut self.adding.items {
            if let Stage::Waits(path) = &i.stage {
                read.push((i.id, path.clone()));
                i.stage = Stage::Hearing(0.0);
            }
        }
        self.read_files(read);
    }
    fn read_files(&mut self, files: Vec<(u64, PathBuf)>) {
        let stop = |id: &u64| {
            let i = self.adding.items.iter().find(|i| i.id == *id);
            i.map(|i| i.stop.clone()).unwrap_or_default()
        };
        let read: Vec<_> = files
            .into_iter()
            .map(|(id, p)| (stop(&id), id, p))
            .collect();
        let dir = self
            .speech
            .dir
            .clone()
            .filter(|_| self.speech.missing(true).is_empty());
        let runs = self.speech.works();
        let tell = self.adding.tell.clone();
        // One after the other: fifty readers at once would take the whole computer.
        std::thread::spawn(move || {
            let mut engine = None;
            for (stop, id, path) in read {
                let say = |h| {
                    let heard = tell.send((id, h)).is_ok();
                    crate::app::wake();
                    heard
                };
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let read = match (&dir, audio::is_recording(&name)) {
                    (_, false) => papers::read(&path).map_err(|why| why.text().into()),
                    _ if !runs => Err(t!("voice.too_old_for_recording").into()),
                    (None, true) => {
                        say(Heard::Waits(path));
                        continue;
                    }
                    (Some(dir), true) => {
                        let last = std::cell::Cell::new(-1.0_f32);
                        let far = |x: f32| {
                            if x - last.get() >= 0.01 {
                                last.set(x);
                                say(Heard::Far(x));
                            }
                        };
                        recording(&path, dir, &mut engine, &stop, &far)
                    }
                };
                if !say(Heard::Read(read)) {
                    return;
                }
            }
        });
    }
    fn add_save(&mut self) {
        let Some(live) = &self.live else {
            // The sample has no server. The page is there, its file is not.
            let to = self.add_to();
            let items = std::mem::take(&mut self.adding.items);
            for mut i in items {
                match i.stage {
                    Stage::Ready(mut paper) => {
                        paper.bytes = None;
                        self.add_page(i.page, &paper, &to);
                    }
                    stage => {
                        i.stage = stage;
                        self.adding.items.push(i);
                    }
                }
            }
            return self.add_done();
        };
        if self.offline {
            let why = t!("voice.offline_add");
            return self.warn(why, ToastAct::None);
        }
        let to = self.add_to();
        for i in &mut self.adding.items {
            let paper = match &i.stage {
                Stage::Ready(p) | Stage::Failed(_, Some(p)) => p.clone(),
                _ => continue,
            };
            if let Some(bytes) = &paper.bytes {
                live.keep_file(i.page, paper.name.clone(), bytes.clone());
            }
            i.stage = Stage::Going(to.clone(), paper);
        }
        // What has no file to send is a page at once.
        let bare = |i: &Item| match &i.stage {
            Stage::Going(_, p) if p.bytes.is_none() => Some(i.page),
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
        let here = |i: &Item| i.page == page && matches!(i.stage, Stage::Going(..));
        let Some(at) = self.adding.items.iter().position(here) else {
            return;
        };
        let Stage::Going(to, paper) = self.adding.items[at].stage.clone() else {
            return;
        };
        match kept {
            Ok(()) => {
                self.adding.items.remove(at);
                self.add_page(page, &paper, &to);
            }
            Err(why) => {
                self.adding.items[at].stage = Stage::Failed(why, Some(paper));
                self.adding.news = true;
            }
        }
        if !self.adding.going() {
            self.add_done();
        }
    }
    /// What the dialog says right now.
    fn add_to(&self) -> To {
        To {
            private: self.adding.private,
            project: self.adding.project.clone(),
        }
    }
    fn add_page(&mut self, page: Id, paper: &Paper, to: &To) {
        let mut parts = paper.pages(page).into_iter();
        self.adding.seen[usize::from(!to.private)] = true;
        let mut above: Option<String> = None;
        for (n, md) in parts.by_ref().enumerate() {
            let title = match n {
                0 => paper.title.clone(),
                n => format!("{}, {}", paper.title, n + 1),
            };
            let id = if n == 0 { page } else { Id::new_v4() };
            let (above_it, project) = (above.as_deref(), to.project.as_deref());
            let slug = self.page_from(id, above_it, &title, md.clone(), to.private, project);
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
            n => tn!("voice.documents", n),
        };
        let said = match std::mem::take(&mut self.adding.seen) {
            // One sentence for all of them says nothing that is wrong for one.
            [true, true] => t!("voice.added", what = what),
            [_, false] => t!("voice.added_private", what = what),
            [false, true] => t!("voice.added_team", what = what),
        };
        self.page_step(Did::Added(done), said);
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
        while let Ok((id, said)) = self.adding.heard.try_recv() {
            heard = true;
            // It may have been taken off the list while it was read.
            if let Some(i) = self.adding.items.iter_mut().find(|i| i.id == id) {
                self.adding.news |=
                    matches!(i.stage, Stage::Hearing(_)) && matches!(said, Heard::Read(_));
                i.stage = match said {
                    Heard::Far(x) => Stage::Hearing(x),
                    Heard::Waits(path) => Stage::Waits(path),
                    Heard::Read(Ok(p)) => Stage::Ready(p.into()),
                    Heard::Read(Err(why)) => Stage::Failed(why, None),
                };
            }
        }
        // Somebody closed the dialog and went on working. It comes back when nothing is in its way.
        let shown = matches!(self.dialog(), Some(Overlay::Adding));
        if self.adding.news && (shown || self.free()) {
            self.adding.news = false;
            if !shown && !self.adding.items.is_empty() {
                self.ov = Some(Overlay::Adding);
                heard = true;
            }
        }
        if let Some(path) = self.adding.fetched.take() {
            heard = true;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.say(t!("voice.in_your_downloads", name = name), ToastAct::None);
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
