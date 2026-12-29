//! What the agents do right now, and the questions that wait at an issue.
use chrono::{TimeDelta, Utc};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use zack_app::model::*;
use zack_app::now::{Life, Lives};
use zack_app::state::{Act, Screen, State};
use zack_app::{keys, views};
use zack_proto::{
    Presence,
    now::{Doing, Verb},
};

struct Ui(Runtime<State>);
impl Ui {
    fn of(s: State) -> Self {
        Self::sized(s, (1440.0, 900.0))
    }
    fn sized(s: State, size: (f32, f32)) -> Self {
        let mut rt = Runtime::new(s, views::view, size, Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        rt.enable_key_warnings();
        let mut ui = Self(rt);
        ui.rest();
        ui
    }
    fn rest(&mut self) {
        for dt in [0.0, 0.0, 0.5, 0.5] {
            self.0.frame(dt);
        }
    }
    fn run(&mut self, act: Act) {
        self.0.update(|s, tx| s.run(act, tx));
        self.rest();
    }
    fn key(&mut self, key: Key) {
        let mods = Mods::default();
        self.0.key(KeyEvent { key, mods });
        self.rest();
    }
    fn keys(&mut self, text: &str) {
        // The second key of a chord comes within a second.
        for c in text.chars() {
            let (key, mods) = (Key::Text(c.to_string()), Mods::default());
            self.0.key(KeyEvent { key, mods });
            self.0.frame(0.1);
        }
        self.rest();
    }
    fn at(&self, key: &str) -> (f32, f32) {
        let found = self.0.find(key);
        found.unwrap_or_else(|| panic!("{key} is not on screen"))
    }
    fn click(&mut self, key: &str) {
        let (x, y) = self.at(key);
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.rest();
    }
    fn label(&self, key: &str) -> Option<String> {
        let all = self.0.elements();
        // The place in the list has the key of its row, and no label.
        let mut of = all.iter().filter(|e| e.key.as_deref() == Some(key));
        of.find_map(|e| e.label.clone())
    }
    fn s(&self) -> &State {
        &self.0.state
    }
}
fn life(session: &str, issue: &str, state: Presence, ago: i64) -> Life {
    let doing = Doing {
        verb: Verb::Edit,
        object: Some("src/auth.rs".into()),
    };
    Life {
        session: session.into(),
        agent: session.into(),
        issue: Some(issue.into()),
        state,
        doing: Some(doing),
        sign: Some(Utc::now() - TimeDelta::seconds(ago)),
    }
}
/// The sample with these questions, each with its issue, and nothing else in the Inbox.
fn asks(of: &[(&str, &str, AskKind)]) -> State {
    let mut s = State::mock();
    let like = s.db.inbox.iter().find(|a| a.kind == AskKind::Single);
    let like = like.unwrap().clone();
    s.db.inbox.clear();
    for (id, issue, kind) in of {
        s.db.inbox.push(Ask {
            id: (*id).into(),
            issue: (*issue).into(),
            kind: *kind,
            ..like.clone()
        });
    }
    s.db.snoozed.clear();
    s.db.derive();
    s
}
fn plain(s: &State) -> [String; 2] {
    let open = s.db.issues.iter().filter(|i| !i.draft && i.st == St::Todo);
    let mut ids = open.map(|i| i.id.clone());
    [ids.next().unwrap(), ids.next().unwrap()]
}

#[test]
fn the_card_and_the_row_say_what_the_agent_does() {
    let mut s = State::mock();
    let [one, other] = plain(&s);
    let lives = vec![life("codex-mini", &one, Presence::Working, 8)];
    s.lives = Lives::new(lives, Utc::now());
    let mut ui = Ui::of(s);
    ui.run(Act::Go(Screen::Issues));
    for board in [false, true] {
        ui.run(Act::Board(board));
        let row = |id: &str| ui.label(&format!("row-{id}")).unwrap();
        assert!(row(&one).ends_with(", Editing auth.rs"), "{}", row(&one));
        assert!(!row(&other).contains("auth.rs"));
    }
    // Finished work has no such line: the server takes the issue off the session.
    ui.0.update(|s, _| {
        let mut free = life("codex-mini", "", Presence::Working, 8);
        free.issue = None;
        s.lives = Lives::new(vec![free], Utc::now());
    });
    ui.rest();
    assert!(!ui.label(&format!("row-{one}")).unwrap().contains("auth.rs"));
}

#[test]
fn the_large_view_shows_who_needs_somebody_first_and_only_shows() {
    let mut s = State::mock();
    let lives = vec![
        life("claude-mara", "Z-45", Presence::Idle, 9),
        life("opencode-studio", "Z-53", Presence::Working, 9),
        life("codex-mini", "Z-38", Presence::Working, 900),
        life("codex-hetzner", "Z-42", Presence::WaitingForHuman, 9),
    ];
    s.lives = Lives::new(lives, Utc::now());
    let mut ui = Ui::of(s);
    ui.keys("gn");
    assert!(ui.s().wall);
    let order = [
        "codex-hetzner",
        "codex-mini",
        "opencode-studio",
        "claude-mara",
    ];
    let y = order.map(|id| ui.at(&format!("now-{id}")).1);
    assert!(y.is_sorted(), "{y:?}");
    let all = ui.0.elements();
    let buttons = all.iter().filter(|e| e.role == "button");
    let names: Vec<_> = buttons.filter_map(|e| e.label.as_deref()).collect();
    assert_eq!(names, ["Close, Esc"], "nothing else can be pressed");
    // A key of the list behind it does nothing here.
    ui.keys("x");
    assert!(ui.s().sel.is_empty() && ui.s().wall);
    ui.keys("ga");
    assert!(ui.s().wall && ui.s().screen == Screen::Inbox);
    ui.key(Key::Escape);
    assert!(!ui.s().wall);
}
#[test]
fn a_long_line_stays_in_its_place_and_keeps_its_age() {
    for (width, board) in [(960.0, false), (1440.0, false), (1000.0, true)] {
        let mut s = State::mock();
        let [one, _] = plain(&s);
        let mut long = life("codex-mini", &one, Presence::Working, 125);
        long.doing = Some(Doing {
            verb: Verb::Edit,
            object: Some(format!("{}.rs", "a_long_name_".repeat(4))),
        });
        s.lives = Lives::new(vec![long], Utc::now());
        let mut ui = Ui::sized(s, (width, 900.0));
        ui.run(Act::Go(Screen::Issues));
        ui.run(Act::Board(board));
        let all = ui.0.elements();
        let of = |start: &str| {
            let mut texts = all.iter().filter(|e| e.text.is_some());
            let found = texts.find(|e| e.text.as_deref().unwrap().starts_with(start));
            found.unwrap_or_else(|| panic!("no {start}")).rect
        };
        let key = format!("row-{one}");
        let row = all
            .iter()
            .find(|e| e.key.as_deref() == Some(&*key) && e.label.is_some());
        let row = row.unwrap().rect;
        let (words, age) = (of("Last: "), of("· 2 min"));
        assert!(words[2] >= 40.0, "{width}: {words:?}");
        assert!(words[0] + words[2] <= age[0], "{width}: {words:?} {age:?}");
        assert!(
            age[0] + age[2] <= row[0] + row[2],
            "{width}: {age:?} {row:?}"
        );
    }
}

#[test]
fn a_question_is_opened_from_its_issue_by_its_own_id() {
    use AskKind::*;
    let [one, other] = plain(&State::mock());
    let of = [
        ("a", one.as_str(), Single),
        ("b", one.as_str(), Multi),
        ("c", other.as_str(), Single),
        ("r", one.as_str(), Review),
    ];
    for board in [false, true] {
        let mut ui = Ui::of(asks(&of));
        ui.run(Act::Go(Screen::Issues));
        ui.run(Act::Board(board));
        let button = |id: &str| format!("questions-{id}");
        let says = |ui: &Ui, id: &str| ui.label(&button(id));
        assert_eq!(says(&ui, &one), Some(format!("2 questions about {one}")));
        assert_eq!(says(&ui, &other), Some(format!("1 question about {other}")));
        assert!(ui.s().toast.is_none());
        // It opens the first question, and neither the issue nor anything else.
        ui.click(&button(&one));
        assert_eq!(ui.s().screen, Screen::Inbox);
        assert_eq!(ui.s().item.as_deref(), Some("a"));
        assert!(ui.s().open.is_none() && ui.s().lift.is_none());

        // Answered elsewhere between the look and the press: B is not taken for A.
        ui.run(Act::Go(Screen::Issues));
        ui.0.update(|s, _| s.db.inbox.retain(|a| a.id != "a"));
        ui.run(Act::Question("a".into()));
        let said = ui.s().toast.as_ref().map(|t| t.text.clone());
        assert_eq!(said.as_deref(), Some("This question is no longer open"));
        assert_eq!(ui.s().screen, Screen::Issues);
        assert_eq!(says(&ui, &one), Some(format!("1 question about {one}")));
        ui.click(&button(&one));
        assert_eq!(ui.s().item.as_deref(), Some("b"));

        // While issues are picked a press picks. Work to accept is no question.
        ui.run(Act::Go(Screen::Issues));
        ui.run(Act::Pick(other.clone()));
        assert_eq!(says(&ui, &one), None);
        ui.run(Act::Unselect);
        ui.0.update(|s, _| s.db.inbox.retain(|a| a.id == "r"));
        ui.rest();
        assert_eq!(says(&ui, &one), None);
    }
}
/// A, then B, then A again: each press means the one it shows. The cases are those of the thread
/// notifications in T3 Code (MIT, see THIRD-PARTY-NOTICES.md).
#[test]
fn the_same_question_can_come_back() {
    let [one, _] = plain(&State::mock());
    let of = [
        ("a", one.as_str(), AskKind::Single),
        ("b", one.as_str(), AskKind::Single),
    ];
    let mut ui = Ui::of(asks(&of));
    let first = ui.s().db.inbox[0].clone();
    let shown = |ui: &Ui| ui.s().db.questions(&one).map(|(id, n)| (id.to_owned(), n));
    assert_eq!(shown(&ui), Some(("a".into(), 2)));
    // Put off, it is not waiting now.
    ui.0.update(|s, _| {
        s.db.inbox.retain(|a| a.id != "a");
        s.db.snoozed.push(first.clone());
    });
    assert_eq!(shown(&ui), Some(("b".into(), 1)));
    ui.0.update(|s, _| {
        s.db.snoozed.clear();
        s.db.inbox.insert(0, first);
    });
    assert_eq!(shown(&ui), Some(("a".into(), 2)));
    ui.run(Act::Question("a".into()));
    assert_eq!(ui.s().item.as_deref(), Some("a"));
    // A question about nothing belongs to no issue.
    ui.0.update(|s, _| s.db.inbox.iter_mut().for_each(|a| a.issue.clear()));
    assert_eq!(ui.s().db.questions(""), None);
}
#[test]
fn the_list_opens_a_question_by_key() {
    let [one, _] = plain(&State::mock());
    let mut ui = Ui::of(asks(&[("a", one.as_str(), AskKind::Single)]));
    ui.run(Act::Go(Screen::Issues));
    ui.0.update(|s, _| s.cur = one.clone());
    ui.rest();
    ui.keys("q");
    assert_eq!(ui.s().screen, Screen::Inbox);
    assert_eq!(ui.s().item.as_deref(), Some("a"));
}
#[test]
fn time_is_drawn_only_where_a_line_shows_it() {
    let [one, _] = plain(&State::mock());
    let drawn = |state, screen| {
        let mut s = State::mock();
        s.db.agents.clear();
        s.lives = Lives::new(vec![life("codex-mini", &one, state, 5)], Utc::now());
        let mut ui = Ui::of(s);
        ui.run(Act::Go(screen));
        ui.0.update(|s, tx| {
            s.freeze();
            s.poll(tx.clock(), tx);
        });
        // A quarter of a minute.
        let mut drawn = 0;
        for _ in 0..15 {
            ui.0.frame(1.0);
            ui.0.update(|s, tx| drawn += usize::from(s.poll(tx.clock(), tx)));
        }
        drawn
    };
    let works = drawn(Presence::Working, Screen::Issues);
    assert!((1..=5).contains(&works), "{works}");
    assert_eq!(drawn(Presence::Working, Screen::Wiki), 0);
    assert_eq!(drawn(Presence::Idle, Screen::Issues), 0);
}
