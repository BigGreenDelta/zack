//! What the person has in front of them. A decision counts only for exactly that, and only once it has
//! been visible for a moment. [`State::run`] asks here before every act, whichever way it came.
use super::*;
use rune::{El, el};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

/// The moment. The second half of a double click and a key typed ahead were meant for whatever was
/// there before.
const SETTLE: f64 = 0.4;

const NEW: &str = "Not counted. This question has only just appeared.";
const CHANGED: &str = "Not counted. This question has just changed.";
const GONE: &str = "Not counted. This question is no longer open.";
const COVERED: &str = "Not counted. Something covers the question.";
const DRAFT: &str = "This question has changed. Read it, then press Enter to send.";

/// One version of one question.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    id: String,
    print: u64,
}
impl Card {
    /// `revision` is everything on the card that a decision rests on. If any of it changes, it is
    /// another card.
    pub fn new(id: &str, revision: impl Hash) -> Self {
        let mut h = DefaultHasher::new();
        revision.hash(&mut h);
        Self {
            id: id.into(),
            print: h.finish(),
        }
    }
}
struct Seen {
    card: Card,
    /// It took the place of an older version of itself.
    changed: bool,
    /// It takes answers from this time on.
    from: f64,
}
pub(super) struct Sight {
    /// Names the marker of this state, so a state that replaces another one starts unseen.
    nr: u64,
    seen: Option<Seen>,
    last: Option<Card>,
    /// Whoever walks to a question has chosen it and need not wait.
    walked: Option<Card>,
    /// What the snooze menu was opened for.
    menu: Option<Card>,
    /// The version each reply was written for, and from when on it may be sent.
    drafts: HashMap<String, (Card, f64)>,
}
impl Default for Sight {
    fn default() -> Self {
        static NR: AtomicU64 = AtomicU64::new(0);
        Self {
            nr: NR.fetch_add(1, Ordering::Relaxed),
            seen: None,
            last: None,
            walked: None,
            menu: None,
            drafts: HashMap::new(),
        }
    }
}

/// Everything on the card that a decision rests on. Left out are the age, which ticks, the revision,
/// which nobody sees, and the person's own ticks.
fn card(db: &Db, a: &Ask) -> Card {
    let Ask {
        id,
        issue,
        kind,
        from,
        to,
        at: _,
        q,
        cx,
        key,
        collection,
        opts,
        keys,
        minutes,
        remote: _,
        target,
    } = a;
    let mut h = DefaultHasher::new();
    (
        issue,
        *kind as u8,
        from,
        to,
        q,
        cx,
        key,
        collection,
        minutes,
    )
        .hash(&mut h);
    target.as_ref().map(Value::to_string).hash(&mut h);
    for o in opts {
        (&o.label, &o.note).hash(&mut h);
    }
    for k in keys {
        (&k.name, &k.right).hash(&mut h);
    }
    // Where the key goes and what it may do there.
    for who in [from, to] {
        db.agent(who).map(|a| &a.machine).hash(&mut h);
    }
    let vault = db.vault.iter().filter(|c| c.name == *collection);
    let scope = vault.flat_map(|c| &c.keys).find(|k| k.0 == *key);
    scope.hash(&mut h);
    if *kind == AskKind::Handoff {
        let stand = db.issue(issue).and_then(|i| i.stand.as_ref());
        stand.map(|s| (&s.done, &s.next)).hash(&mut h);
    }
    Card::new(id, h.finish())
}
/// News about something else keeps what the person has ticked. A new version starts afresh.
pub(super) fn keep_ticks(old: &Db, new: &mut Db) {
    for n in 0..new.inbox.len() {
        let now = &new.inbox[n];
        let before = old.inbox.iter().find(|a| a.id == now.id);
        let Some(before) = before.filter(|a| a.kind == AskKind::Multi) else {
            continue;
        };
        if card(old, before) == card(new, now) {
            for (o, was) in new.inbox[n].opts.iter_mut().zip(&before.opts) {
                o.on = was.on;
            }
        }
    }
}

impl State {
    pub fn card(&self, a: &Ask) -> Card {
        card(&self.db, a)
    }
    /// The card that stands in the Inbox under this id, as it is now. A new kind of card is named here.
    fn card_of(&self, id: &str) -> Option<Card> {
        self.ask(id).map(|a| self.card(a))
    }
    /// Something lies on the card, or it is not there at all.
    fn covered(&self) -> bool {
        self.screen != Screen::Inbox
            || self.locked.is_some()
            || self.ov.is_some()
            || self.team
            || self.open.is_some()
    }
    /// An invisible mark beside the card. It comes and goes in the very frame that draws the card or
    /// covers it, so its handlers know when the card came into sight.
    pub fn watch(&self) -> Option<El> {
        let id = self.item.as_ref().filter(|_| !self.covered())?;
        let card = self.card_of(id)?;
        let mark = el()
            .key(format!("seen-{}-{id}-{:x}", self.sight.nr, card.print))
            .absolute(0.0, 0.0)
            .size(0.0, 0.0)
            .inert()
            .on_mount(move |s: &mut State, tx: &mut Tx| {
                s.sight.appear(card.clone(), tx.clock());
                tx.live_only();
            })
            .on_unmount(|s: &mut State, tx: &mut Tx| {
                s.sight.last = s.sight.seen.take().map(|x| x.card);
                tx.live_only();
            });
        Some(mark)
    }
    /// The guard for any card in the Inbox: whether exactly this one has been in sight for a moment, and
    /// if not, what to say. `State::run` asks it for every act that [`State::refusal`] names.
    pub fn shown(&self, card: &Card, now: f64) -> Result<(), &'static str> {
        if self.covered() {
            return Err(COVERED);
        }
        match &self.sight.seen {
            Some(s) if s.card == *card && now >= s.from => Ok(()),
            Some(s) if s.card == *card && !s.changed => Err(NEW),
            Some(s) if s.card.id == card.id => Err(CHANGED),
            _ => Err(NEW),
        }
    }
    /// The reply to edit. Its first letter binds it to the version on screen.
    pub fn write(&mut self, card: &Card) -> &mut TextEdit {
        let edit = self.reply.entry(card.id.clone()).or_default();
        if edit.text.is_empty() {
            let bound = (card.clone(), 0.0);
            self.sight.drafts.insert(card.id.clone(), bound);
        }
        edit
    }

    /// Why this act does not count.
    fn refusal(&self, act: &Act, now: f64) -> Option<&'static str> {
        if let (Act::MenuRun(n), Some(Overlay::Menu(m))) = (act, &self.ov)
            && let Some(Act::Snooze(..)) = m.items.get(*n).map(|i| &i.act)
        {
            return self.stale_menu();
        }
        let (Act::Choose(id, _)
        | Act::Tick(id, _)
        | Act::TickKey(id, _)
        | Act::Access(id, _)
        | Act::Reply(id)
        | Act::SnoozeMenu(id)
        | Act::Snooze(id, _)
        | Act::Dismiss(id)) = act
        else {
            return None;
        };
        if matches!(act, Act::Dismiss(_)) && self.db.quiet.iter().any(|q| q.id == *id) {
            return None;
        }
        let Some(card) = self.card_of(id) else {
            return Some(GONE);
        };
        if matches!(act, Act::Reply(_)) {
            if self.reply.get(id).is_none_or(|t| t.text.trim().is_empty()) {
                return None;
            }
            let bound = self.sight.drafts.get(id);
            if !bound.is_some_and(|(c, from)| *c == card && now >= *from) {
                return Some(DRAFT);
            }
        }
        self.shown(&card, now).err()
    }
    /// Why the open snooze menu no longer holds.
    fn stale_menu(&self) -> Option<&'static str> {
        let Some(Overlay::Menu(m)) = &self.ov else {
            return None;
        };
        let id = m.items.iter().find_map(|i| match &i.act {
            Act::Snooze(id, _) => Some(id),
            _ => None,
        })?;
        match self.card_of(id) {
            None => Some(GONE),
            now if now == self.sight.menu => None,
            _ => Some(CHANGED),
        }
    }
    /// The one place every act passes. True: it does not count, and the person has been told.
    pub(super) fn stops(&mut self, act: &Act, tx: &mut Tx) -> bool {
        let now = tx.clock();
        let Some(why) = self.refusal(act, now) else {
            match act {
                Act::Item(id) => {
                    let seen = self.sight.seen.as_ref().map(|s| &s.card);
                    self.sight.walked = self.card_of(id).filter(|c| Some(c) != seen);
                }
                Act::SnoozeMenu(id) => self.sight.menu = self.card_of(id),
                _ => {}
            }
            return false;
        };
        match act {
            Act::MenuRun(_) => self.ov = None,
            // Told once, the next deliberate Enter sends.
            Act::Reply(id) if why == DRAFT => {
                if let Some(c) = self.card_of(id) {
                    self.sight.drafts.insert(id.clone(), (c, now + SETTLE));
                }
            }
            _ => {}
        }
        self.tell(why, tx);
        true
    }
    /// A menu goes with its question.
    pub(super) fn close_stale_menu(&mut self, tx: &mut Tx) {
        if let Some(why) = self.stale_menu() {
            self.ov = None;
            self.tell(why, tx);
        }
    }
    /// A key was meant for the question behind an open layer.
    pub fn tell_covered(&mut self, tx: &mut Tx) {
        tx.instant();
        self.pointer = false;
        self.tell(COVERED, tx);
    }
    /// Ignored input changes nothing, so what Z would bring back stays.
    fn tell(&mut self, why: &str, tx: &mut Tx) {
        let kept = self.kept.take();
        self.say(why, ToastAct::None);
        self.kept = kept;
        self.arm(tx);
    }
    /// Somebody is still typing for what was there before. The moment starts when the hands rest.
    pub fn typed(&mut self, now: f64) {
        if let Some(s) = self.sight.seen.as_mut().filter(|s| now < s.from) {
            s.from = now + SETTLE;
        }
    }
}
impl Sight {
    fn appear(&mut self, card: Card, now: f64) {
        let last = self.last.take();
        let changed = last.is_some_and(|l| l.id == card.id && l != card);
        let chosen = self.walked.take().is_some_and(|w| w == card);
        self.seen = Some(Seen {
            from: if chosen { now } else { now + SETTLE },
            changed,
            card,
        });
    }
}
