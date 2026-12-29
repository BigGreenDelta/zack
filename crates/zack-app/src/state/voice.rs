//! Speaking instead of typing. The microphone is open only while somebody sees it on screen, the words
//! are made on this computer, and they stand where the caret is. The speech model comes once, after a
//! person said yes to its size.
use super::*;
use crate::document::edit::Spot;
use std::path::PathBuf;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};
use target::About;
use wiki::Did;
use zack_speech::model::{self, Model};
use zack_speech::{Engine, Fail, Mic, NoMic, Stop};

/// Held for less than this, the key works like a switch: once to begin, once to end.
const TAP: f64 = 0.4;
/// The model leaves the memory when nobody spoke for this long.
const REST: Duration = Duration::from_secs(300);
/// The key to hold, as Handy has it.
pub const KEYS: &str = if cfg!(target_os = "macos") {
    "Alt Space"
} else {
    "Ctrl Space"
};

/// A field that takes spoken words.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Title,
    Details,
    /// The description and the comment of this issue.
    About(String),
    Comment(String),
    /// Own words for this question.
    Reply(String),
    /// The note about this contact.
    Note(String),
    /// The open wiki page, by its key.
    Page(String, Spot),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Voice {
    /// The button: begin where the caret is in this place, or end.
    Press(Place),
    /// Fetch what is missing for the microphone, or for recordings as well.
    Fetch(bool),
    StopFetch,
    Remove,
}
/// Where a microphone stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Draft,
    Comment,
    Reply,
    Note,
    Page,
}
impl Place {
    /// The key of its button.
    pub fn key(self) -> &'static str {
        match self {
            Self::Draft => "speak-draft",
            Self::Comment => "speak-comment",
            Self::Reply => "speak-reply",
            Self::Note => "speak-note",
            Self::Page => "speak-page",
        }
    }
}
impl Field {
    pub fn place(&self) -> Place {
        match self {
            Self::Title | Self::Details => Place::Draft,
            Self::About(_) | Self::Comment(_) => Place::Comment,
            Self::Reply(_) => Place::Reply,
            Self::Note(_) => Place::Note,
            Self::Page(..) => Place::Page,
        }
    }
}

#[derive(Debug, Default)]
pub enum Now {
    #[default]
    Idle,
    /// The microphone is open, or the system still asks whether it may.
    Listening {
        into: Field,
        /// How loud it is, and for how many seconds it has been listening.
        level: f32,
        secs: u32,
        /// When the key went down. Nothing for the button.
        held: Option<f64>,
        /// True: write it. False: forget it.
        end: mpsc::Sender<bool>,
    },
    Writing(Field),
}
/// The model on its way here.
#[derive(Debug)]
pub struct Fetching {
    pub have: u64,
    pub all: u64,
    pub stop: Stop,
}
#[derive(Debug)]
pub enum Heard {
    Level(f32, u32),
    /// It closed by itself, and what was said is being written.
    Closed,
    Words(Result<String, Fail>),
    NoMic(NoMic),
    Have(u64),
    Model(Result<(), Fail>),
}
type Tell = mpsc::Sender<Heard>;
/// Listens until it is told to end. Tests put their own ear here.
type Ear = fn(PathBuf, mpsc::Receiver<bool>, Tell);

pub struct Speech {
    /// Where the models are. Nothing in pictures and tests.
    pub dir: Option<PathBuf>,
    pub now: Now,
    pub fetching: Option<Fetching>,
    /// Bytes the models take on this disk.
    pub space: u64,
    pub ear: Ear,
    tell: Tell,
    heard: mpsc::Receiver<Heard>,
}
impl Default for Speech {
    fn default() -> Self {
        let (tell, heard) = mpsc::channel();
        Self {
            dir: None,
            now: Now::Idle,
            fetching: None,
            space: 0,
            ear: listen,
            tell,
            heard,
        }
    }
}
impl Speech {
    /// The models that still have to come. `people`: also the one that tells voices apart.
    pub fn missing(&self, people: bool) -> Vec<&'static Model> {
        let all: &[&'static Model] = match people {
            true => &[&model::WORDS, &model::PEOPLE],
            false => &[&model::WORDS],
        };
        let here = |m: &Model| self.dir.as_ref().is_some_and(|d| m.is_here(d));
        all.iter().copied().filter(|m| !here(m)).collect()
    }
    /// "528 MB", as the browser would say it.
    pub fn size(models: &[&Model]) -> String {
        mb(models.iter().map(|m| m.size).sum())
    }
    pub fn at(&self) -> Option<Place> {
        match &self.now {
            Now::Idle => None,
            Now::Listening { into, .. } | Now::Writing(into) => Some(into.place()),
        }
    }
    /// Whether there is a microphone to press at all.
    pub fn works(&self) -> bool {
        zack_speech::runs()
    }
}
pub fn mb(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1e6).round())
}

/// The engine is loaded once and stays until nobody has spoken for a while.
static ENGINE: Mutex<Option<(Engine, Instant)>> = Mutex::new(None);
/// Uses it, and loads it first when it is not there.
fn with<T>(
    dir: &std::path::Path,
    f: impl FnOnce(&mut Engine) -> Result<T, Fail>,
) -> Result<T, Fail> {
    let mut held = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
    if held.is_none() {
        *held = Some((Engine::open(dir)?, Instant::now()));
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(REST);
                let mut held = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
                if held.as_ref().is_none_or(|h| h.1.elapsed() >= REST) {
                    *held = None;
                    return;
                }
            }
        });
    }
    let Some((engine, used)) = held.as_mut() else {
        return Err(Fail::NoModel);
    };
    let out = f(engine);
    *used = Instant::now();
    out
}
fn listen(dir: PathBuf, end: mpsc::Receiver<bool>, tell: Tell) {
    std::thread::spawn(move || {
        let say = |h| {
            let _ = tell.send(h);
            crate::app::wake();
        };
        let mic = match Mic::open() {
            Ok(mic) => mic,
            Err(why) => return say(Heard::NoMic(why)),
        };
        // It is ready by the time the first sentence is over.
        let early = dir.clone();
        std::thread::spawn(move || with(&early, |_| Ok(())));
        let start = Instant::now();
        let write = loop {
            match end.recv_timeout(Duration::from_millis(80)) {
                Ok(write) => break write,
                Err(mpsc::RecvTimeoutError::Disconnected) => break false,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let secs = start.elapsed().as_secs() as u32;
            if mic.lost() || secs >= 30 * 60 {
                say(Heard::Closed);
                break true;
            }
            say(Heard::Level(mic.level(), secs));
        };
        let wave = mic.finish();
        if write {
            say(Heard::Words(with(&dir, |e| e.words(&wave, &Stop::new()))));
        }
    });
}

/// Puts spoken words where the caret is, with a space where one belongs. The caret ends behind them.
fn put_words(edit: &mut TextEdit, words: &str) {
    let (a, b) = (edit.anchor.min(edit.focus), edit.anchor.max(edit.focus));
    let before = edit.text[..a].chars().next_back();
    let after = edit.text[b..].chars().next();
    let open = |c: char| c.is_whitespace() || "([{\"„“‚«".contains(c);
    let front = if before.is_some_and(|c| !open(c)) {
        " "
    } else {
        ""
    };
    let back = if after.is_some_and(char::is_alphanumeric) {
        " "
    } else {
        ""
    };
    edit.insert(&format!("{front}{words}{back}"));
}

impl State {
    /// The field of this place that has the caret, or the one that is meant when none has it.
    fn field_at(&self, place: Place) -> Option<Field> {
        Some(match place {
            Place::Draft if self.draft.title.focused => Field::Title,
            Place::Draft => Field::Details,
            Place::Comment => {
                let id = self.open.clone()?;
                match self.desc_edit.focused {
                    true => Field::About(id),
                    false => Field::Comment(id),
                }
            }
            Place::Reply => Field::Reply(self.item.clone()?),
            Place::Note => Field::Note(self.contacts.open.clone()?),
            Place::Page => {
                let spot = self.wiki.ed.focus?;
                Field::Page(self.wiki.page.clone(), spot)
            }
        })
    }
    /// The place whose field has the caret right now.
    fn place_now(&self) -> Option<Place> {
        let reply = |s: &Self| {
            let id = s.item.as_ref()?;
            s.reply.get(id).filter(|e| e.focused).map(|_| Place::Reply)
        };
        match self.dialog() {
            Some(Overlay::NewIssue) => {
                let on = self.draft.title.focused || self.draft.desc.focused;
                return on.then_some(Place::Draft);
            }
            Some(_) => return None,
            None => {}
        }
        if self.open.is_some() {
            let on = self.comment.focused || self.desc_edit.focused;
            return on.then_some(Place::Comment);
        }
        match self.screen {
            Screen::Inbox => reply(self),
            Screen::Wiki => self.wiki.ed.focus.map(|_| Place::Page),
            _ if self.on_contacts() => self.contacts.note.focused.then_some(Place::Note),
            _ => None,
        }
    }
    /// The field is still on screen.
    fn in_sight(&self, f: &Field) -> bool {
        let clear = self.dialog().is_none();
        match f {
            Field::Title | Field::Details => matches!(self.dialog(), Some(Overlay::NewIssue)),
            Field::About(id) | Field::Comment(id) => clear && self.open.as_ref() == Some(id),
            Field::Reply(id) => {
                let here = self.screen == Screen::Inbox && self.open.is_none();
                clear && here && self.item.as_ref() == Some(id)
            }
            Field::Note(id) => {
                clear && self.on_contacts() && self.contacts.open.as_ref() == Some(id)
            }
            Field::Page(page, spot) => {
                let here = self.screen == Screen::Wiki && self.wiki.page == *page;
                clear && here && self.wiki.ed.fields.contains_key(spot)
            }
        }
    }
    fn edit_of(&mut self, f: &Field) -> Option<&mut TextEdit> {
        if !self.in_sight(f) {
            return None;
        }
        Some(match f {
            Field::Title => &mut self.draft.title,
            Field::Details => &mut self.draft.desc,
            Field::About(_) => &mut self.desc_edit,
            Field::Comment(_) => &mut self.comment,
            Field::Note(_) => &mut self.contacts.note,
            Field::Page(_, spot) => return self.wiki.ed.field(*spot),
            Field::Reply(id) => {
                let card = self.card_of(id)?;
                self.write(&card)
            }
        })
    }

    pub(super) fn voice(&mut self, v: Voice) {
        match v {
            Voice::Press(place) => match &self.speech.now {
                Now::Idle => self.speak(place, None),
                Now::Listening { .. } => self.hush(true),
                Now::Writing(_) => {}
            },
            Voice::Fetch(people) => self.fetch_speech(people),
            Voice::StopFetch => {
                if let Some(f) = &self.speech.fetching {
                    f.stop.cancel();
                }
            }
            Voice::Remove => {
                self.hush(false);
                let mut held = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
                *held = None;
                drop(held);
                let Some(dir) = &self.speech.dir else {
                    return;
                };
                match model::remove(dir) {
                    Ok(()) => {
                        let freed = mb(std::mem::take(&mut self.speech.space));
                        let said = format!("Speech model removed. {freed} are free again.");
                        self.say(said, ToastAct::None);
                    }
                    Err(why) => self.warn(why.to_string(), ToastAct::None),
                }
            }
        }
    }
    /// Opens the microphone, or says what is missing for it.
    fn speak(&mut self, place: Place, held: Option<f64>) {
        if !self.speech.works() {
            let why = "This computer's processor is too old to write down speech.";
            return self.warn(why, ToastAct::None);
        }
        let missing = self.speech.missing(false);
        if !missing.is_empty() {
            let size = Speech::size(&missing);
            let item = |icon, text: String, act| MenuItem {
                glyph: Glyph::Icon(icon),
                text,
                on: false,
                act,
            };
            let fetch = Act::Voice(Voice::Fetch(false));
            let items = match &self.speech.fetching {
                Some(_) => {
                    let stop = Act::Voice(Voice::StopFetch);
                    vec![item(&icons::X, "Stop the download".into(), stop)]
                }
                None => vec![
                    item(&icons::ARROWDOWN, format!("Download {size} once"), fetch),
                    item(&icons::X, "Not now".into(), Act::CloseOverlay),
                ],
            };
            let title = "Speech is written on this computer";
            return self.menu(About::Nothing, title, place.key(), items);
        }
        if place == Place::Page && self.wiki.ed.focus.is_none() {
            // Nobody clicked into the text, so it goes on at its end.
            let last = self.wiki.ed.doc.blocks.last().map(|b| b.id);
            if last.is_some_and(|id| self.wiki.ed.write_below(id)) {
                self.wiki_turned();
            }
        }
        let (Some(into), Some(dir)) = (self.field_at(place), self.speech.dir.clone()) else {
            return;
        };
        let (end, ended) = mpsc::channel();
        (self.speech.ear)(dir, ended, self.speech.tell.clone());
        self.speech.now = Now::Listening {
            into,
            level: 0.0,
            secs: 0,
            held,
            end,
        };
    }
    /// Closes the microphone.
    fn hush(&mut self, write: bool) {
        self.speech.now = match std::mem::take(&mut self.speech.now) {
            Now::Listening { into, end, .. } => {
                let _ = end.send(write);
                if write { Now::Writing(into) } else { Now::Idle }
            }
            now => now,
        };
    }
    /// The key that is held to speak, and Esc, which forgets what was said. True: it is used up.
    pub fn voice_key(&mut self, e: &rune::KeyEvent, tx: &mut Tx) -> bool {
        let listening = matches!(self.speech.now, Now::Listening { .. });
        if listening && matches!(e.key, rune::Key::Escape) {
            tx.instant();
            self.hush(false);
            return true;
        }
        let m = &e.mods;
        let chord = match cfg!(target_os = "macos") {
            true => m.alt && !m.ctrl && !m.cmd && !m.shift,
            // `cmd` is Ctrl there, and which of the two is set depends on the window system.
            false => (m.ctrl || m.cmd) && !m.alt && !m.shift,
        };
        if !chord || tx.physical_key() != Some(rune::PhysicalKeyCode::Space) {
            return false;
        }
        if listening {
            if !tx.key_repeat() {
                tx.instant();
                self.hush(true);
            }
            return true;
        }
        let Some(place) = self.place_now() else {
            return false;
        };
        if !tx.key_repeat() && matches!(self.speech.now, Now::Idle) {
            tx.instant();
            self.speak(place, Some(tx.clock()));
            self.arm(tx);
        }
        true
    }
    /// A key came up. True when it was the one that was held to speak.
    pub fn voice_key_up(&mut self, tx: &mut Tx) -> bool {
        let Now::Listening { held: Some(at), .. } = &mut self.speech.now else {
            return false;
        };
        let long = tx.clock() - *at >= TAP;
        if let Now::Listening { held, .. } = &mut self.speech.now {
            *held = None;
        }
        if long {
            tx.instant();
            self.hush(true);
        }
        long
    }
    fn fetch_speech(&mut self, people: bool) {
        let models = self.speech.missing(people);
        let (Some(dir), None) = (self.speech.dir.clone(), &self.speech.fetching) else {
            return;
        };
        let (stop, tell) = (Stop::new(), self.speech.tell.clone());
        self.speech.fetching = Some(Fetching {
            have: 0,
            all: models.iter().map(|m| m.size).sum(),
            stop: stop.clone(),
        });
        std::thread::spawn(move || {
            let say = |h| {
                let _ = tell.send(h);
                crate::app::wake();
            };
            let (mut before, last) = (0, std::cell::Cell::new(0));
            for m in models {
                let far = |have: u64| {
                    let have = before + have;
                    if have.abs_diff(last.get()) > 2_000_000 {
                        last.set(have);
                        say(Heard::Have(have));
                    }
                };
                if let Err(why) = m.fetch(&dir, &stop, &far) {
                    return say(Heard::Model(Err(why)));
                }
                before += m.size;
            }
            say(Heard::Model(Ok(())));
        });
    }

    /// What the ear and the download said since the last look.
    pub(super) fn hear_voice(&mut self, tx: &mut Tx) -> bool {
        let mut news = false;
        // Nobody is heard without seeing it.
        if let Now::Listening { into, .. } = &self.speech.now
            && !self.in_sight(into)
        {
            self.hush(true);
            news = true;
        }
        while let Ok(h) = self.speech.heard.try_recv() {
            news = true;
            match h {
                Heard::Level(l, s) => {
                    if let Now::Listening { level, secs, .. } = &mut self.speech.now {
                        (*level, *secs) = (l, s);
                    }
                }
                Heard::Closed => self.hush(true),
                Heard::NoMic(why) => {
                    self.speech.now = Now::Idle;
                    let why = match why {
                        NoMic::Forbidden => {
                            "Zack may not use the microphone. Allow it in the settings of your system."
                        }
                        NoMic::Missing => "No microphone found",
                    };
                    self.warn(why, ToastAct::None);
                }
                Heard::Words(said) => {
                    let Now::Writing(into) = &self.speech.now else {
                        continue;
                    };
                    let into = into.clone();
                    self.speech.now = Now::Idle;
                    match said {
                        Ok(words) => self.land(&into, &words, tx),
                        Err(Fail::Silent) => self.warn("Nothing was heard", ToastAct::None),
                        Err(why) => self.warn(why.to_string(), ToastAct::None),
                    }
                }
                Heard::Have(have) => {
                    if let Some(f) = &mut self.speech.fetching {
                        f.have = have;
                    }
                }
                Heard::Model(got) => {
                    self.speech.fetching = None;
                    self.speech.space = self.speech.dir.as_ref().map_or(0, |d| model::space(d));
                    match got {
                        Ok(()) if self.adding.waits() => self.write_recordings(),
                        Ok(()) => {
                            let said = "Speech is ready. Press the microphone and speak.";
                            self.say(said, ToastAct::None);
                        }
                        Err(Fail::Stopped) => {
                            let said = "Stopped. The next download goes on from here.";
                            self.say(said, ToastAct::None);
                        }
                        Err(why) => self.warn(why.to_string(), ToastAct::None),
                    }
                }
            }
        }
        if news {
            tx.instant();
        }
        news
    }
    fn land(&mut self, into: &Field, words: &str, tx: &mut Tx) {
        let Some(edit) = self.edit_of(into) else {
            // The field went away in the meantime. What was said is not lost.
            tx.copy(words.to_owned());
            let said = "The field is gone. Your words are in the clipboard.";
            return self.warn(said, ToastAct::None);
        };
        let before = edit.text.clone();
        put_words(edit, words);
        let after = edit.text.clone();
        if let Field::Page(_, spot) = into {
            self.wiki.ed.pause();
            self.wiki.ed.typed(*spot);
            self.wiki.ed.pause();
            self.wiki_turned();
            self.wiki_done(tx);
        }
        let n = words.split_whitespace().count();
        let said = match n {
            1 => "1 word written".to_owned(),
            n => format!("{n} words written"),
        };
        self.page_step(Did::Said(into.clone(), before, after), said);
    }
    /// Takes spoken words out again, unless somebody wrote on.
    pub(super) fn unsay(&mut self, into: &Field, before: &str, after: &str) -> Result<(), String> {
        let stays = || "The text is another one now. Your words stay in it.".to_owned();
        let edit = self.edit_of(into).ok_or_else(stays)?;
        if edit.text != after {
            // Rune took them back already.
            return if edit.text == before {
                Ok(())
            } else {
                Err(stays())
            };
        }
        if let Field::Page(..) = into {
            return self.unsay_page().then_some(()).ok_or_else(stays);
        }
        super::caret::put(edit, before);
        Ok(())
    }
}

#[cfg(test)]
#[path = "voice_tests.rs"]
mod tests;
