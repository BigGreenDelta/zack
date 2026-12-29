//! Files on a question: what came with it, and what goes along with the answer. They reach the server
//! before the answer does, so whoever asked never reads an answer whose files are still on the way.
use super::*;
use crate::sync::Moved;
use rune::{ClipboardContent, FileDialogOptions, Image, ImageCache};
use std::path::PathBuf;
use std::sync::Arc;
use zack_proto::{Id, original};

/// Nobody answers one question with more than this on purpose.
const MOST: usize = 10;
/// What the server takes here, by the ending of the name.
const ENDS: [&str; 18] = [
    "png", "jpg", "jpeg", "gif", "webp", "mp4", "webm", "mov", "m4a", "mp3", "pdf", "txt", "log",
    "md", "csv", "json", "zip", "diff",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Clip {
    /// Look for files on this computer, for the answer to this question.
    Choose(String),
    Add(String, Vec<PathBuf>),
    /// Not this one.
    Leave(String, Id),
    /// Fetch a file of a question and open it.
    Open(Id),
}
/// A file that goes along with an answer.
pub struct Held {
    pub id: Id,
    pub name: String,
    bytes: Vec<u8>,
    /// On its way, or there already.
    sent: bool,
}
/// The answer that waits for its files, and the question as it was when it was given.
struct Going {
    ask: Ask,
    /// The answers that were on the card, because `choice` counts them.
    offered: Vec<Opt>,
    choice: usize,
    text: Option<String>,
}
enum Seen {
    Asked,
    Loading(Image),
    Ready(Image, [u32; 2]),
    Failed,
}
#[derive(Default)]
pub struct Clips {
    held: HashMap<String, Vec<Held>>,
    going: Option<Going>,
    seen: HashMap<Id, Seen>,
    cache: Option<ImageCache>,
    /// Something is dragged over the card that would take it.
    pub over: bool,
}
impl Clips {
    pub fn held(&self, ask: &str) -> &[Held] {
        self.held.get(ask).map_or(&[], Vec::as_slice)
    }
    /// Whether the answer to it is given and only its files are still on the way.
    pub fn going(&self, ask: &str) -> bool {
        self.going.as_ref().is_some_and(|g| g.ask.id == ask)
    }
    /// The picture and its size, once it is here.
    pub fn picture(&self, id: Id) -> Option<(&Image, [u32; 2])> {
        match self.seen.get(&id)? {
            Seen::Ready(image, size) => Some((image, *size)),
            _ => None,
        }
    }
    /// Pictures that have been decoded since the last look.
    fn develop(&mut self) -> bool {
        let mut changed = false;
        for seen in self.seen.values_mut() {
            if let Seen::Loading(image) = seen
                && let Some(size) = image.size()
            {
                *seen = Seen::Ready(image.clone(), size);
                changed = true;
            }
        }
        changed
    }
}
/// Whether an answer to it can bring files. A key is released in the browser, a suggestion is
/// approved or not, and finished work is an issue and no question.
pub fn takes(kind: AskKind) -> bool {
    matches!(kind, AskKind::Single | AskKind::Multi)
}
/// Whether a file with this name may land on this computer.
pub fn known(name: &str) -> bool {
    ENDS.contains(&&*ending(name))
}
fn ending(name: &str) -> String {
    let end = name.rsplit_once('.').map_or("", |x| x.1);
    end.to_ascii_lowercase()
}
/// Only pictures by their first bytes. What a name says is not enough to hand it to a decoder.
fn drawn(bytes: &[u8]) -> bool {
    let webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    let others: [&[u8]; 3] = [b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff", b"GIF8"];
    webp || others.iter().any(|magic| bytes.starts_with(magic))
}

impl State {
    pub(super) fn clip_with(&mut self, clip: &Clip, tx: &mut Tx) {
        let Clip::Choose(ask) = clip else { return };
        let ask = ask.clone();
        let options = FileDialogOptions::new().filter(t!("asks.files"), &ENDS);
        tx.open_files(options, move |s: &mut Self, chosen, _| match chosen {
            Ok(Some(files)) => s.apply(Act::Clip(Clip::Add(ask.clone(), files))),
            Ok(None) => {}
            Err(e) => s.warn(t!("asks.no_files_chosen", why = e.0), ToastAct::None),
        });
    }
    pub(super) fn clip(&mut self, clip: Clip) {
        match clip {
            Clip::Choose(_) => {}
            Clip::Add(ask, files) => {
                self.clips.over = false;
                for path in files {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let large = std::fs::metadata(&path)
                        .is_ok_and(|m| m.is_file() && m.len() > original::MOST as u64);
                    let read = match large {
                        true => Err(t!("asks.is_too_large", name = name)),
                        false => {
                            std::fs::read(&path).map_err(|_| t!("asks.cannot_be_read", name = name))
                        }
                    };
                    match read {
                        Ok(bytes) => self.clip_add(&ask, &name, bytes),
                        Err(why) => self.warn(why, ToastAct::None),
                    }
                }
            }
            Clip::Leave(ask, id) => {
                if self.clips.going(&ask) {
                    return;
                }
                let held = self.clips.held.entry(ask).or_default();
                let gone = held.iter().position(|h| h.id == id).map(|n| held.remove(n));
                // It is there already if the answer did not get through.
                if let (Some(live), true) = (&self.live, gone.is_some_and(|h| h.sent)) {
                    live.drop_file(id);
                }
            }
            Clip::Open(id) => match &self.live {
                Some(live) if !self.offline => {
                    live.load_file(id);
                    self.say(t!("asks.fetching"), ToastAct::None);
                }
                Some(_) => self.warn(t!("asks.on_the_server"), ToastAct::None),
                None => self.say(t!("asks.sample_no_files"), ToastAct::None),
            },
        }
    }
    fn clip_add(&mut self, ask: &str, name: &str, bytes: Vec<u8>) {
        if !self.ask(ask).is_some_and(|a| takes(a.kind)) || self.clips.going(ask) {
            return;
        }
        let why = if !original::is_name(name) || !known(name) {
            Some(t!("asks.is_no_kind", name = name))
        } else if bytes.is_empty() {
            Some(t!("asks.is_empty", name = name))
        } else if self.clips.held(ask).len() == MOST {
            Some(t!("asks.is_one_too_many", name = name))
        } else {
            None
        };
        if let Some(why) = why {
            return self.warn(why, ToastAct::None);
        }
        let held = Held {
            id: Id::new_v4(),
            name: name.to_owned(),
            bytes,
            sent: false,
        };
        self.clips
            .held
            .entry(ask.to_owned())
            .or_default()
            .push(held);
    }
    /// A picture or files from the clipboard, for the open question. False if there are none.
    pub fn clip_paste(&mut self, c: &ClipboardContent) -> bool {
        let Some(ask) = self.item.clone() else {
            return false;
        };
        if !self.ask(&ask).is_some_and(|a| takes(a.kind)) {
            return false;
        }
        if !c.files().is_empty() {
            self.apply(Act::Clip(Clip::Add(ask, c.files().to_vec())));
            return true;
        }
        let Some(image) = c.image() else {
            return false;
        };
        let n = self.clips.held(&ask).len() + 1;
        self.clip_add(&ask, &format!("picture-{n}.png"), image.png().to_vec());
        true
    }

    /// Sends the files of an answer ahead of it. False once there is nothing to wait for.
    pub(super) fn clips_first(&mut self, ask: &Ask, choice: usize, text: Option<&str>) -> bool {
        if self.clips.held(&ask.id).is_empty() {
            return false;
        }
        let there = |h: &Held| ask.files.iter().any(|f| f.id == h.id);
        let Some(live) = self.live.as_ref() else {
            // The sample has no server.
            self.clips.held.remove(&ask.id);
            return false;
        };
        if self.clips.held(&ask.id).iter().all(there) {
            self.clips.held.remove(&ask.id);
            return false;
        }
        if self.clips.going(&ask.id) {
            // The first answer counts.
            return true;
        }
        if self.offline {
            self.warn(t!("asks.files_need_the_server"), ToastAct::None);
            return true;
        }
        let Some(on) = ask.remote.as_ref().and_then(|r| r.id.parse::<Id>().ok()) else {
            self.warn(t!("asks.cannot_go_yet"), ToastAct::None);
            return true;
        };
        for h in self.clips.held.get_mut(&ask.id).into_iter().flatten() {
            if !h.sent {
                h.sent = true;
                live.hang_file(h.id, on, h.name.clone(), h.bytes.clone());
            }
        }
        let Some(card) = self.ask(&ask.id).cloned() else {
            return true;
        };
        self.clips.going = Some(Going {
            ask: card,
            offered: ask.opts.clone(),
            choice,
            text: text.map(str::to_owned),
        });
        true
    }
    /// The answer goes as soon as the card itself says that its files are there, so it is an answer to
    /// the question as the server has it now.
    pub(super) fn clips_there(&mut self) -> bool {
        if self.clips_closed() {
            return true;
        }
        let Some(going) = self.clips.going.take() else {
            return false;
        };
        let Some(now) = self.ask(&going.ask.id).cloned() else {
            self.clips.held.remove(&going.ask.id);
            return true;
        };
        // The words, and for several answers what was ticked.
        let same = self.card(&going.ask) == self.card(&now) && self.offered(&now) == going.offered;
        if !same {
            let why = t!("asks.question_changed");
            self.warn(why, ToastAct::None);
            return true;
        }
        let there = |h: &Held| now.files.iter().any(|f| f.id == h.id);
        if !self.clips.held(&now.id).iter().all(there) {
            self.clips.going = Some(going);
            return false;
        }
        self.decide(&now.id, going.choice, going.text);
        true
    }
    /// The question was closed elsewhere while files were on their way to it. They are taken back,
    /// or they would look like a part of the answer that counts.
    fn clips_closed(&mut self) -> bool {
        let sent = |held: &[Held]| held.iter().any(|h| h.sent);
        let all = self.clips.held.iter();
        let gone = all.filter(|(id, held)| sent(held) && self.ask(id).is_none());
        let gone: Vec<String> = gone.map(|(id, _)| id.clone()).collect();
        for id in &gone {
            for h in self.clips.held.remove(id).unwrap_or_default() {
                if let (Some(live), true) = (&self.live, h.sent) {
                    live.drop_file(h.id);
                }
            }
        }
        let going = self.clips.going.take_if(|g| gone.contains(&g.ask.id));
        if going.is_some() {
            self.warn(t!("asks.closed_meanwhile"), ToastAct::None);
        }
        !gone.is_empty()
    }
    /// How a file fared. Whose it is not, hears nothing here.
    pub(super) fn clip_moved(&mut self, id: Id, moved: Moved) -> Option<Moved> {
        match moved {
            Moved::Seen(bytes) => {
                let bytes = bytes.ok().filter(|b| drawn(b));
                let cache = self
                    .clips
                    .cache
                    .get_or_insert_with(|| ImageCache::new(Arc::new(crate::app::wake)));
                let seen = bytes.map_or(Seen::Failed, |b| Seen::Loading(cache.load(b)));
                self.clips.seen.insert(id, seen);
                None
            }
            Moved::Hung(Ok(())) => {
                if let Some(live) = &mut self.live {
                    live.pull();
                }
                None
            }
            Moved::Hung(Err(why)) => {
                for h in self.clips.held.values_mut().flatten() {
                    h.sent &= h.id != id;
                }
                self.clips.going = None;
                self.warn(t!("asks.not_answered_yet", why = why), ToastAct::None);
                None
            }
            other => Some(other),
        }
    }
    /// Asks for the pictures of the open question and shows those that are here.
    pub(super) fn look_at_files(&mut self) -> bool {
        let open = self.item.as_ref().and_then(|id| self.ask(id));
        let wanted: Vec<Id> = open
            .into_iter()
            .flat_map(|a| &a.files)
            .filter(|f| f.picture() && !self.clips.seen.contains_key(&f.id))
            .map(|f| f.id)
            .collect();
        if let Some(live) = self.live.as_ref().filter(|_| !self.offline) {
            for id in wanted {
                live.see_file(id);
                self.clips.seen.insert(id, Seen::Asked);
            }
        }
        self.clips.develop()
    }
    #[cfg(any(debug_assertions, feature = "tooling"))]
    pub fn sample_picture(&mut self, id: Id, bytes: Vec<u8>) {
        self.clip_moved(id, Moved::Seen(Ok(bytes)));
    }
    #[cfg(any(debug_assertions, feature = "tooling"))]
    pub fn sample_held(&mut self, ask: &str, name: &str) {
        self.clip_add(ask, name, vec![0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_for_a_question_that_was_closed_meanwhile_are_taken_back() {
        let mut s = State::mock();
        let at = s.db.inbox.iter().position(|a| takes(a.kind)).unwrap();
        let ask = s.db.inbox[at].clone();
        s.clip_add(&ask.id, "a.png", vec![1]);
        s.clips.held.get_mut(&ask.id).unwrap()[0].sent = true;
        s.clips.going = Some(Going {
            offered: s.offered(&ask),
            ask: ask.clone(),
            choice: 0,
            text: None,
        });
        assert!(!s.clips_there() && s.clips.going(&ask.id));
        s.db.inbox.remove(at);
        assert!(s.clips_there());
        assert!(s.clips.held(&ask.id).is_empty() && !s.clips.going(&ask.id));
        let said = &s.toast.as_ref().unwrap().text;
        assert_eq!(said, "This question is closed. Your answer was not sent.");
    }
    #[test]
    fn finished_work_takes_no_files() {
        assert!(!takes(AskKind::Review) && takes(AskKind::Single));
    }
}
