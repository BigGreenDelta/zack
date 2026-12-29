//! The question that came last, in the menu bar of a Mac and the tray of Windows and Linux: one press
//! answers it, and whoever pressed is back at work. The icon is there only while something waits.
//!
//! An answer is offered only if the menu shows all of the question. Everything else opens the card.
use super::links;
use crate::model::{Ask, AskKind};
use crate::state::{Act, State};
use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx};
use std::hash::{DefaultHasher, Hash, Hasher};
use zack_proto::card::spelled;

/// Letters in a line of the menu, and lines that a question may take.
const WIDE: usize = 72;
const LINES: usize = 6;
const INBOX: &str = "inbox";

#[derive(Default)]
pub struct Corner {
    pub(super) app: Option<AppHandle<State>>,
    icon: Option<Tray>,
    /// Open questions, the one that came last at the end.
    came: Vec<String>,
    shown: Option<Shown>,
    /// The system has no place for it. It is not asked again and again.
    refused: bool,
}

/// What the menu says, and which question it is about, as it was when it was shown.
#[derive(Clone, Debug, PartialEq, Hash)]
struct Shown {
    count: usize,
    ask: String,
    said: Vec<String>,
    /// Nothing if it can only be answered in the window.
    answers: Vec<String>,
}
impl Shown {
    /// The name of an entry. An open menu keeps standing while the next question comes in, so every
    /// entry says what it was shown for: `n` is an answer, and without it the question opens.
    fn entry(&self, n: Option<usize>) -> String {
        let mut h = DefaultHasher::new();
        (&self.ask, &self.said, &self.answers).hash(&mut h);
        let n = n.map(|n| n.to_string()).unwrap_or_default();
        format!("{:x}:{n}:{}", h.finish(), self.ask)
    }
    fn menu(&self) -> Vec<TrayItem> {
        let line = |text: &String| TrayItem::Action {
            id: String::new(),
            label: text.clone(),
            enabled: false,
        };
        let mut all: Vec<TrayItem> = self.said.iter().map(line).collect();
        all.push(TrayItem::Separator);
        let picks = self.answers.iter().enumerate();
        all.extend(picks.map(|(n, label)| TrayItem::action(self.entry(Some(n)), label)));
        if !self.answers.is_empty() {
            all.push(TrayItem::Separator);
        }
        all.push(TrayItem::action(
            self.entry(None),
            t!("asks.open_this_question"),
        ));
        if self.count > 1 {
            let more = tn!("asks.all_questions", self.count);
            all.push(TrayItem::action(INBOX, more));
        }
        all
    }
    fn tip(&self) -> String {
        tn!("asks.needs_you", self.count)
    }
}

/// The text in lines that a menu can hold. A word that is longer than a line stays in one piece.
fn lines(text: &str) -> Vec<String> {
    let mut all = vec![];
    for part in text.lines().filter(|l| !l.trim().is_empty()) {
        let mut line = String::new();
        for word in part.split_whitespace() {
            if !line.is_empty() && line.chars().count() + word.chars().count() >= WIDE {
                all.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        all.push(line);
    }
    all
}
fn label(o: &crate::model::Opt) -> String {
    match o.note.as_str() {
        "" => o.label.clone(),
        note => format!("{}: {note}", o.label),
    }
}
fn show(s: &State, a: &Ask, count: usize) -> Shown {
    let mut said = vec![t!("asks.asks", name = s.db.name(&a.from))];
    let question = lines(&spelled(&a.q));
    let context = lines(&spelled(&a.cx));
    let answers: Vec<String> = s.offered(a).iter().map(label).collect();
    let short = |l: &String| l.chars().count() <= WIDE && !l.contains('\n');
    // Spaces and line ends mean something in a command, and a menu shows neither.
    let exact = |text: &str| lines(text).join("\n") == text;
    let whole = a.kind == AskKind::Single
        && !s.hides(a)
        && a.files.is_empty()
        && question.len() + context.len() <= LINES
        && exact(&a.cx)
        && question.iter().chain(&context).chain(&answers).all(short);
    if whole {
        said.extend(question.into_iter().chain(context));
        // The answer becomes a comment only where the person has read this.
        said.extend(s.db.readers(a));
    } else {
        said.extend(question.into_iter().take(2).map(|l| clip(&l)));
    }
    Shown {
        count,
        ask: a.id.clone(),
        said,
        answers: if whole { answers } else { vec![] },
    }
}
fn clip(line: &str) -> String {
    match line.char_indices().nth(WIDE - 1) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.into(),
    }
}

impl Corner {
    /// The question that came last, of those that are open.
    fn last(&mut self, open: &[Ask]) -> Option<String> {
        self.came.retain(|id| open.iter().any(|a| a.id == *id));
        // The first in the inbox is the newest of those that came together.
        for a in open.iter().rev() {
            if !self.came.contains(&a.id) {
                self.came.push(a.id.clone());
            }
        }
        self.came.last().cloned()
    }
}

/// Runs after every poll, on the thread of the window, also while that is hidden.
pub(super) fn poll(s: &mut State) {
    let Some(app) = s.shell.corner.app.clone() else {
        return;
    };
    let shut = s.locked.is_some() || s.welcome.is_some();
    let open: &[Ask] = if shut { &[] } else { &s.db.inbox };
    let last = s.shell.corner.last(open);
    let ask = last.and_then(|id| s.db.inbox.iter().find(|a| a.id == id));
    let now = ask.map(|a| show(s, a, s.db.inbox.len()));
    let corner = &mut s.shell.corner;
    if corner.shown == now || corner.refused {
        return;
    }
    corner.shown = now;
    let Some(now) = &corner.shown else {
        corner.icon = None;
        return;
    };
    if let Some(icon) = &corner.icon {
        icon.set_menu(now.menu());
        icon.set_tooltip(now.tip());
        return;
    }
    let spec = TraySpec::new(super::APP_ID, super::NAME, picture())
        .tooltip(now.tip())
        .menu(now.menu())
        .menu_on_primary_click(true);
    let made = Tray::new(spec, move |event| match event {
        TrayEvent::Menu(id) => app.update(move |s: &mut State, tx: &mut Tx| pressed(s, &id, tx)),
        TrayEvent::Activate { token } => app.update(move |s: &mut State, tx: &mut Tx| {
            rune_notify::bring_to_front();
            links::follow(
                s,
                links::Link::Go(crate::state::Screen::Inbox),
                token.as_deref(),
                tx,
            );
        }),
        _ => {}
    });
    match made {
        Ok(icon) => corner.icon = Some(icon),
        Err(e) => {
            tracing::info!("no tray: {e}");
            corner.refused = true;
        }
    }
}

fn pressed(s: &mut State, id: &str, tx: &mut Tx) {
    if s.locked.is_some() || s.welcome.is_some() {
        return rune_notify::bring_to_front();
    }
    let mut parts = id.splitn(3, ':').skip(1);
    let n = parts.next().and_then(|n| n.parse::<usize>().ok());
    let about = parts.next().unwrap_or_default().to_owned();
    // It counts only for what the menu showed. Meanwhile it may be answered, or say something else.
    let ask = s.db.inbox.iter().find(|a| a.id == about);
    let now = ask.map(|a| show(s, a, 1));
    if let Some(n) = n
        && s.free()
        && now.is_some_and(|now| n < now.answers.len() && now.entry(Some(n)) == id)
    {
        // The menu showed every letter of the question, so nobody has to have seen its card.
        s.pointer = false;
        return s.apply(Act::Choose(about, n));
    }
    let link = match id {
        INBOX => links::Link::Go(crate::state::Screen::Inbox),
        _ => links::Link::Ask(about),
    };
    rune_notify::bring_to_front();
    let token = tx.activation_token().map(str::to_owned);
    links::follow(s, link, token.as_deref(), tx);
}

/// The Z of the app's icon, tile by tile, in one colour. A Mac and Windows tint it for their bar.
fn picture() -> TrayIcon {
    const TILES: [&[u8; 7]; 7] = [
        b"#######", b"#######", b"....###", b"..###..", b"###....", b"#######", b"#######",
    ];
    const SIDE: usize = 44;
    // A tile is five points wide and the gap after it one.
    const STEP: usize = 6;
    let mut points = vec![255; SIDE * SIDE * 4];
    for (n, point) in points.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let inside = |at: usize| {
            let at = at.checked_sub(1)?;
            (at % STEP < STEP - 1 && at / STEP < 7).then_some(at / STEP)
        };
        let tile = inside(n / SIDE).zip(inside(n % SIDE));
        point[3] = match tile {
            Some((y, x)) if TILES[y][x] == b'#' => 255,
            _ => 0,
        };
    }
    TrayIcon::rgba(SIDE as u32, SIDE as u32, points).template(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(q: &str, cx: &str) -> (State, Ask) {
        let s = State::mock();
        let mut all = s.db.inbox.iter();
        let mut a = all.find(|a| a.kind == AskKind::Single).unwrap().clone();
        (a.q, a.cx) = (q.into(), cx.into());
        (s, a)
    }
    #[test]
    fn only_a_question_that_is_shown_in_full_has_its_answers_in_the_menu() {
        let offers = |q: &str, cx: &str| {
            let (s, a) = asked(q, cx);
            !show(&s, &a, 1).answers.is_empty()
        };
        assert!(offers("Ship it?", ""));
        assert!(offers(
            "May it run this command?",
            "cargo test\nrm -rf build"
        ));
        // Too long, a space that a menu does not show, and a letter that hides something.
        assert!(!offers("Ship it?", &"word ".repeat(200)));
        assert!(!offers("Ship it?", &"x".repeat(WIDE + 1)));
        assert!(!offers("May it run this command?", "echo  two"));
        assert!(!offers("May it run this command?", "echo a\u{202e}b"));
        let (s, mut a) = asked("Ship it?", "");
        a.kind = AskKind::Multi;
        assert!(show(&s, &a, 1).answers.is_empty());
    }
    #[test]
    fn a_press_answers_what_the_menu_showed_and_nothing_else() {
        let (mut s, a) = asked("Ship it?", "");
        let at = s.db.inbox.iter().position(|x| x.id == a.id).unwrap();
        s.db.inbox[at] = a.clone();
        let there = |s: &State| s.db.inbox.iter().any(|x| x.id == a.id);
        let yes = show(&s, &a, 1).entry(Some(0));
        let mut tx = Tx::default();
        // It says something else by now, or another question stands there: the card opens instead.
        s.db.inbox[at].q = "Delete it?".into();
        pressed(&mut s, &yes, &mut tx);
        assert!(there(&s));
        let other = s.db.inbox.iter().find(|x| x.id != a.id).unwrap().id.clone();
        let count = s.db.inbox.len();
        pressed(&mut s, &yes.replace(&a.id, &other), &mut tx);
        assert_eq!(s.db.inbox.len(), count);
        s.db.inbox[at].q = "Ship it?".into();
        pressed(&mut s, &yes, &mut tx);
        assert!(!there(&s));
    }
    #[test]
    fn the_question_that_came_last_is_the_one() {
        let mut open = State::mock().db.inbox;
        assert!(open.len() > 2);
        let mut corner = Corner::default();
        let late = open.remove(1);
        assert_eq!(corner.last(&open), Some(open[0].id.clone()));
        open.push(late.clone());
        assert_eq!(corner.last(&open), Some(late.id));
        open.pop();
        assert_eq!(corner.last(&open), Some(open[0].id.clone()));
        assert_eq!(corner.last(&[]), None);
    }
}
