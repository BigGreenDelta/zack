//! Properties of an issue, changed the way a person does it: by key and by mouse, for one and for
//! several. The same against a real server is in `zack-server/tests/desktop/edit.rs`.
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
use std::sync::Arc;
use zack_app::actions::{self, On};
use zack_app::model::{CrmKind, Due, Label, RecordId, St, Stored};
use zack_app::state::props::{Do, Kind, Link};
use zack_app::state::{Act, Overlay, Screen, State, ToastAct};
use zack_app::{keys, views};

const ONE: &str = "Z-40";
const THREE: [&str; 3] = ["Z-39", "Z-40", "Z-50"];

struct Ui(Runtime<State>);
impl Ui {
    /// The list of all issues, after `change` to the sample data.
    fn with(change: impl FnOnce(&mut State)) -> Self {
        Self::sized((1440.0, 900.0), change)
    }
    fn sized(size: (f32, f32), change: impl FnOnce(&mut State)) -> Self {
        let mut s = State::mock();
        s.apply(Act::Go(Screen::Issues));
        // Nothing holds it and it holds nothing.
        for i in s.db.issues.iter_mut().map(Arc::make_mut) {
            i.blocks.retain(|x| x != ONE);
            i.subs.retain(|x| x != ONE);
        }
        let i = s.db.issue_mut(ONE).unwrap();
        (i.blocks, i.subs, i.parent) = (vec![], vec![], String::new());
        change(&mut s);
        s.db.derive();
        let mut rt = Runtime::new(s, views::view, size, Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        rt.enable_key_warnings();
        let mut ui = Self(rt);
        ui.draw();
        ui
    }
    /// The inspector of one plain issue.
    fn open(change: impl FnOnce(&mut State)) -> Self {
        let mut ui = Self::with(change);
        ui.act(Act::Open(ONE.into()));
        ui
    }
    fn picked() -> Self {
        let mut ui = Self::with(|_| ());
        for id in THREE {
            ui.act(Act::Pick(id.into()));
        }
        ui
    }
    fn draw(&mut self) {
        for _ in 0..3 {
            self.0.frame(1.0 / 60.0);
        }
    }
    /// Until nothing slides any more.
    fn rest(&mut self) {
        for _ in 0..60 {
            self.draw();
        }
    }
    fn act(&mut self, act: Act) {
        self.0.update(|s, tx| s.run(act, tx));
        self.draw();
    }
    fn ask(&mut self, kind: Kind) {
        let ids = match self.s().sel.is_empty() {
            true => vec![ONE.to_string()],
            false => self.s().sel.iter().cloned().collect(),
        };
        self.act(Act::Props(Do::Open(kind, ids)));
    }
    fn key(&mut self, key: Key) {
        let mods = Mods::default();
        self.0.key(KeyEvent { key, mods });
        self.draw();
    }
    /// Cmd K, then these letters.
    fn find(&mut self, text: &str) {
        let mods = Mods {
            cmd: true,
            ..Mods::default()
        };
        let key = Key::Command('k');
        self.0.key(KeyEvent { key, mods });
        self.draw();
        self.keys(text);
    }
    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            self.key(Key::Text(c.to_string()));
        }
    }
    fn click(&mut self, key: &str) {
        let at = self.0.find(key);
        let (x, y) = at.unwrap_or_else(|| panic!("{key} is not on screen: {:?}", self.shown("")));
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.draw();
    }
    /// Keys of everything on screen that start like this.
    fn shown(&self, start: &str) -> Vec<String> {
        let all = self.0.elements();
        let keys = all
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.clone());
        keys.filter(|k| k.starts_with(start)).collect()
    }
    fn el(&self, key: &str) -> ElementInfo {
        let mut all = self.0.elements().into_iter();
        // A window that fades has the same names as the one that comes.
        all.find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("{key} is not on screen: {:?}", self.shown("")))
    }
    fn label(&self, key: &str) -> String {
        self.el(key).label.unwrap_or_default()
    }
    /// The name of the open window.
    fn window(&self) -> String {
        let mut all = self.0.elements().into_iter();
        let open = all.find(|e| e.role == "menu" && !e.exiting);
        open.and_then(|e| e.accessible_name).unwrap_or_default()
    }
    /// The cross of the only relation there is.
    fn unlink(&mut self) {
        let all = self.0.elements();
        let cross = |e: &&ElementInfo| {
            let label = e.label.as_deref().unwrap_or_default();
            label.starts_with("Remove “")
        };
        let found: Vec<_> = all.iter().filter(|e| !e.exiting).filter(cross).collect();
        assert_eq!(found.len(), 1, "one relation");
        let [x, y, w, h] = found[0].rect;
        self.0.pointer_down(x + w / 2.0, y + h / 2.0);
        self.0.pointer_up(x + w / 2.0, y + h / 2.0);
        self.draw();
    }
    fn has(&self, key: &str) -> bool {
        self.shown(key).iter().any(|k| k == key)
    }
    fn s(&self) -> &State {
        &self.0.state
    }
    fn issue(&self, id: &str) -> &zack_app::model::Issue {
        self.s().db.issue(id).unwrap()
    }
    fn toast(&self) -> &str {
        self.s().toast.as_ref().map_or("", |t| &t.text)
    }
    fn undo(&mut self) {
        assert_eq!(self.s().toast.as_ref().unwrap().act, ToastAct::Undo);
        self.act(Act::Undo { sure: false });
    }
}
fn bare(s: &mut State) {
    let i = s.db.issue_mut(ONE).unwrap();
    (i.prio, i.due) = (0, None);
    for x in [&mut i.who, &mut i.project, &mut i.milestone, &mut i.cycle] {
        x.clear();
    }
    i.labels.clear();
}
fn day(label: &str, day: i32) -> Option<Due> {
    Some(Due {
        label: label.into(),
        day,
    })
}

#[test]
fn only_what_is_set_is_shown_and_the_plus_has_the_rest() {
    let mut ui = Ui::open(bare);
    assert_eq!(ui.shown("prop-"), ["prop-Status", "prop-more"]);
    ui.click("prop-more");
    let offered = ui.shown("choice-");
    for id in [
        "status", "priority", "who", "project", "due", "planned", "labels", "cycle",
    ] {
        assert!(offered.contains(&format!("choice-{id}")), "{offered:?}");
    }
    // All of it is in sight, down to the last row.
    let [_, y, _, h] = ui.el("props-sheet").rect;
    let last = ui.el(offered.last().unwrap()).rect;
    assert!(last[1] + last[3] <= y + h, "{last:?} {y} {h}");
    // Without a project there is no milestone, and the row says so.
    let e = ui.el("choice-milestone");
    assert!(e.disabled);
    assert_eq!(e.label.unwrap(), "Milestone, Needs a project");
    // Not one of the others leads nowhere.
    for id in offered.iter().filter(|x| *x != "choice-milestone") {
        ui.ask(Kind::All);
        let before = ui.s().db.clone();
        ui.click(id);
        let next = match &ui.s().ov {
            Some(Overlay::Props(x)) => x.kind != Kind::All,
            Some(_) => true,
            None => ui.s().props.adding.is_some(),
        };
        let now = format!("{:?}, {:?}", ui.s().ov, ui.s().toast);
        assert!(next || ui.s().db != before, "{id} does nothing: {now}");
        ui.act(Act::CloseOverlay);
        // Until the old window has faded.
        (0..20).for_each(|_| ui.draw());
    }
}

#[test]
fn half_ticked_means_some_and_one_press_gives_it_to_all() {
    let mut ui = Ui::picked();
    ui.0.state.db.issue_mut("Z-39").unwrap().labels = vec!["backend".into()];
    ui.0.state.db.issue_mut("Z-40").unwrap().labels = vec!["ci".into()];
    ui.keys("l");
    let names = |ui: &Ui, n: usize| ui.issue(THREE[n]).labels.join(" ");
    let at = ui.el("props-sheet").rect;
    ui.click("choice-backend");
    assert_eq!(names(&ui, 0), "backend");
    assert_eq!(names(&ui, 1), "ci backend");
    assert_eq!(names(&ui, 2), "backend");
    assert_eq!(ui.toast(), "2 issues labeled backend");
    // The list is still there, in the same place, for the same issues.
    assert_eq!(ui.el("props-sheet").rect, at);
    assert_eq!(ui.s().sel.len(), 3);
    ui.click("choice-backend");
    assert!(
        THREE
            .iter()
            .all(|id| !ui.issue(id).labels.contains(&"backend".into()))
    );
    assert_eq!(ui.toast(), "backend removed from 3 issues");
    assert_eq!(ui.el("props-sheet").rect, at);
    ui.undo();
    assert!(
        THREE
            .iter()
            .all(|id| ui.issue(id).labels.contains(&"backend".into()))
    );
}

#[test]
fn the_list_of_labels_stays_where_it_opened() {
    let mut ui = Ui::open(bare);
    ui.keys("l");
    let at = ui.el("props-sheet").rect;
    // The first label makes a chip, which moves the `+` the list was opened from.
    ui.click("choice-backend");
    assert!(ui.has("prop-Labels"));
    ui.click("choice-security");
    assert_eq!(ui.el("props-sheet").rect, at);
    assert_eq!(ui.label("prop-Labels"), "Labels: backend, security");
    // Typing goes on after a press.
    ui.keys("perf");
    assert_eq!(ui.shown("choice-"), ["choice-perf"]);
}

#[test]
fn a_window_at_the_edge_stays_inside_and_keeps_its_field_in_place() {
    // Opened from the lowest row, the full list would not fit below it.
    let mut ui = Ui::with(|_| ());
    let rows = ui.shown("row-");
    let low = |k: &&String| {
        let [_, y, _, h] = ui.el(k).rect;
        y + h <= 890.0 && !k.contains("draft")
    };
    let last = rows.iter().rfind(low).unwrap();
    assert!(ui.el(last).rect[1] > 600.0);
    let id = last.trim_start_matches("row-").to_string();
    ui.act(Act::Props(Do::Open(Kind::Labels, vec![id])));
    let [_, y, _, h] = ui.el("props-sheet").rect;
    assert!(y >= 0.0 && y + h <= 900.0, "{y} {h}");
    let field = ui.el("props-labels").rect;
    ui.keys("secur");
    assert_eq!(ui.el("props-labels").rect[1], field[1]);

    // Wide as it is, it stays beside the list and does not lie on it.
    let mut ui = Ui::open(|_| ());
    ui.ask(Kind::Blocks);
    let [x, _, w, _] = ui.el("props-sheet").rect;
    assert!(
        x >= ui.el("inspector").rect[0] && x + w <= 1440.0,
        "{x} {w}"
    );
}

#[test]
fn typing_finds_a_label_or_makes_it() {
    let mut ui = Ui::open(bare);
    ui.keys("l");
    ui.keys("SECUR");
    assert_eq!(ui.shown("choice-"), ["choice-security", "choice-new"]);
    ui.key(Key::Enter);
    assert_eq!(ui.issue(ONE).labels, ["security"]);
    for _ in 0..5 {
        ui.key(Key::Backspace);
    }
    ui.keys("infra");
    assert_eq!(ui.shown("choice-"), ["choice-new"]);
    assert_eq!(ui.label("choice-new"), "New label “infra”");
    ui.key(Key::Enter);
    assert_eq!(ui.issue(ONE).labels, ["security", "infra"]);
    // The field is free for the next one, and the same name is not made twice.
    assert!(ui.s().props.find.text.is_empty());
    ui.keys("Infra");
    assert!(!ui.has("choice-new"));
}

#[test]
fn a_label_is_renamed_from_its_row() {
    let mut ui = Ui::open(|_| ());
    ui.keys("l");
    ui.keys("back");
    ui.key(Key::Function(2));
    assert_eq!(ui.s().props.find.text, "backend");
    ui.keys("s");
    ui.key(Key::Enter);
    let db = &ui.s().db;
    assert!(db.labels.iter().any(|l| l.name == "backends"));
    assert!(db.labels.iter().all(|l| l.name != "backend"));
    assert!(
        db.issues
            .iter()
            .any(|i| i.labels.contains(&"backends".into()))
    );
    assert!(
        db.issues
            .iter()
            .all(|i| !i.labels.contains(&"backend".into()))
    );
    // Back in the list it came from.
    assert!(ui.has("props-labels"));
}

#[test]
fn a_label_that_got_another_name_meanwhile_is_asked_about() {
    let mut ui = Ui::open(|_| ());
    ui.keys("l");
    ui.keys("back");
    ui.key(Key::Function(2));
    ui.keys("s");
    ui.0.update(|s, _| {
        let mut all = s.db.labels.iter_mut();
        all.find(|l| l.name == "backend").unwrap().name = "server".into();
    });
    let has = |ui: &Ui, name: &str| ui.s().db.labels.iter().any(|l| l.name == name);
    ui.key(Key::Enter);
    assert!(has(&ui, "server") && !has(&ui, "backends"));
    assert!(ui.toast().contains("server"));
    ui.key(Key::Enter);
    assert!(has(&ui, "backends") && !has(&ui, "server"));
}

#[test]
fn a_start_day_is_understood_before_it_is_taken() {
    let mut ui = Ui::open(bare);
    ui.ask(Kind::Planned);
    // The sample day is a Sunday, so next week starts tomorrow and is not said twice.
    assert_eq!(ui.shown("choice-"), ["choice-today", "choice-tomorrow"]);
    ui.keys("morgen");
    assert_eq!(ui.label("choice-typed"), "Mon, Dec 28");
    ui.key(Key::Enter);
    assert_eq!(ui.label("prop-Planned"), "Start date: Starts Dec 28");
    assert_eq!(ui.toast(), "Z-40 starts Dec 28");

    ui.click("prop-Planned");
    ui.keys("9.1.");
    assert_eq!(ui.label("choice-typed"), "Sat, Jan 9, 2027");
    ui.key(Key::Enter);
    assert_eq!(ui.label("prop-Planned"), "Start date: Starts Jan 9");

    // Nonsense changes nothing and says so.
    ui.click("prop-Planned");
    ui.keys("xyz");
    let all = ui.0.elements();
    let says = |e: &ElementInfo| {
        e.text
            .as_deref()
            .is_some_and(|t| t.starts_with("No day in that"))
    };
    assert!(ui.shown("choice-").is_empty() && all.iter().any(says));
    ui.key(Key::Enter);
    assert_eq!(ui.label("prop-Planned"), "Start date: Starts Jan 9");
    ui.key(Key::Escape);
    // A press right after the window opens counts, while it still grows.
    ui.click("prop-Planned");
    ui.click("choice-none");
    assert!(!ui.has("prop-Planned"));
    assert_eq!(ui.toast(), "Start date of Z-40 cleared");
}

#[test]
fn backlog_says_that_it_runs_out_three_days_before() {
    let ui = |left: i32| {
        Ui::open(|s| {
            let today = s.db.timeline.today;
            s.db.me = "leo".into();
            let i = s.db.issue_mut(ONE).unwrap();
            i.stored = Stored::Backlog;
            i.creator = "leo".into();
            i.expires = day("Jan 1", today + left);
        })
    };
    assert!(!ui(4).has("runs-out"));
    let mut ui = ui(3);
    assert!(ui.has("runs-out"));
    ui.click("keep-issue");
    assert!(!ui.has("runs-out"));
    let left = ui.issue(ONE).expires.as_ref().unwrap().day - ui.s().db.timeline.today;
    assert_eq!((left, ui.toast()), (7, "Z-40 kept for 7 days"));
}

#[test]
fn private_says_what_stands_in_the_way() {
    let mut ui = Ui::open(|s| {
        s.db.me = "leo".into();
        let i = s.db.issue_mut(ONE).unwrap();
        (i.creator, i.who) = ("leo".into(), "jonas".into());
    });
    let why = "Assign it to yourself or your agent first";
    ui.click("prop-more");
    let row = ui.el("choice-private");
    assert!(row.disabled);
    // The reason takes its own line, the name stays readable.
    assert!(row.rect[3] > 40.0, "{:?}", row.rect);
    assert_eq!(row.label.unwrap(), format!("Only you see it, {why}"));
    ui.act(Act::CloseOverlay);
    ui.act(Act::Props(Do::Private(vec![ONE.into()], true)));
    assert!(!ui.issue(ONE).private);
    assert_eq!(ui.toast(), why);

    ui.act(Act::Assign(vec![ONE.into()], "leo".into()));
    ui.click("prop-more");
    ui.click("choice-private");
    assert!(ui.issue(ONE).private);
    // The window is still there, and the same row shares it again.
    ui.click("choice-private");
    assert!(!ui.issue(ONE).private);
    assert_eq!(ui.toast(), "Everyone in the workspace can see Z-40");
}

#[test]
fn only_the_owner_is_asked_about_private() {
    let mut ui = Ui::open(|s| {
        s.db.me = "leo".into();
        s.db.issue_mut(ONE).unwrap().creator = "jonas".into();
    });
    ui.click("prop-more");
    assert!(ui.el("choice-private").disabled);
    let rows = actions::rows(ui.s(), &On::Issues(vec![ONE.into()]));
    let private = |r: &actions::Row| matches!(r.act, Act::Props(Do::Private(..)));
    assert!(!rows.iter().any(private));
}

#[test]
fn sub_issues_are_typed_one_after_the_other() {
    let mut ui = Ui::open(|_| ());
    ui.click("prop-more");
    ui.click("choice-sub");
    ui.keys("Ask first");
    ui.key(Key::Enter);
    ui.keys("Then do it");
    ui.key(Key::Enter);
    let subs = ui.issue(ONE).subs.clone();
    let title = |id: &String| ui.issue(id).title.clone();
    assert_eq!(
        subs.iter().map(title).collect::<Vec<_>>(),
        ["Ask first", "Then do it"]
    );
    let project = ui.issue(ONE).project.clone();
    assert!(
        subs.iter()
            .all(|x| ui.issue(x).project == project && ui.issue(x).parent == ONE)
    );
    // In the order they were typed, however the replica lists them.
    ui.0.update(|s, _| s.db.issue_mut(ONE).unwrap().subs.reverse());
    ui.draw();
    let all = ui.0.elements();
    let at = |x: &str| all.iter().rposition(|e| e.text.as_deref() == Some(x));
    assert!(at("Ask first").unwrap() < at("Then do it").unwrap());
    ui.act(Act::Status(vec![subs[0].clone()], St::Done));
    let texts: Vec<_> = ui.0.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(texts.contains(&"1 of 2".to_string()), "{texts:?}");
}

#[test]
fn a_parent_is_never_a_child_or_from_somewhere_else() {
    let mut ui = Ui::open(|s| {
        let project = s.db.issue(ONE).unwrap().project.clone();
        let near: Vec<String> = (s.db.issues.iter())
            .filter(|i| i.project == project && !i.draft && i.id != ONE && i.st != St::Done)
            .map(|i| i.id.clone())
            .collect();
        assert!(near.len() > 1, "{near:?}");
        // ONE is above the first of them.
        s.db.issue_mut(ONE).unwrap().subs = vec![near[0].clone()];
        s.db.issue_mut(&near[0]).unwrap().parent = ONE.into();
    });
    let child = ui.issue(ONE).subs[0].clone();
    ui.ask(Kind::Parent);
    let offered = ui.shown("choice-");
    assert!(!offered.is_empty());
    for x in &offered {
        let id = x.trim_start_matches("choice-");
        assert!(id != ONE && id != child, "{id}");
        assert_eq!(ui.issue(id).project, ui.issue(ONE).project);
    }
    let to = offered[0].trim_start_matches("choice-").to_string();
    ui.keys(to.trim_start_matches("Z-"));
    ui.key(Key::Enter);
    assert_eq!(ui.issue(ONE).parent, to);
    assert!(ui.issue(&to).subs.contains(&ONE.into()));
    ui.unlink();
    assert_eq!(
        (&*ui.issue(ONE).parent, ui.toast()),
        ("", "Z-40 stands on its own now")
    );
    assert!(!ui.issue(&to).subs.contains(&ONE.into()));
}

#[test]
fn every_relation_can_be_made_and_removed() {
    for kind in [
        Kind::BlockedBy,
        Kind::Blocks,
        Kind::Relates,
        Kind::Duplicate,
    ] {
        let mut ui = Ui::open(|s| {
            let i = s.db.issue_mut("Z-50").unwrap();
            (i.blocks, i.relates, i.duplicate) = (vec![], vec![], String::new());
            let i = s.db.issue_mut(ONE).unwrap();
            (i.relates, i.duplicate) = (vec![], String::new());
        });
        let before = ui.s().db.clone();
        ui.ask(kind.clone());
        ui.keys("50");
        ui.key(Key::Enter);
        assert!(ui.has("relations"), "{kind:?}");
        let changed = ui.issue(ONE) != before.issue(ONE).unwrap();
        assert!(changed, "{kind:?} did nothing");
        // Neither a circle nor the same once more is offered.
        ui.ask(kind.clone());
        ui.keys("50");
        assert!(!ui.has("choice-Z-50"), "{kind:?}");
        ui.act(Act::CloseOverlay);
        ui.unlink();
        assert!(!ui.has("relations"), "{kind:?}");
        for id in [ONE, "Z-50"] {
            let (now, then) = (ui.issue(id), before.issue(id).unwrap());
            assert_eq!(now.blocks, then.blocks);
            assert_eq!(now.relates, then.relates);
            assert_eq!(now.duplicate, then.duplicate);
        }
    }
}

/// Every change, once for one issue and once for three: one toast, and one undo for all of it.
#[test]
fn one_undo_takes_back_the_whole_selection() {
    type Make = fn(Vec<String>) -> Do;
    let changes: [(&str, Make); 7] = [
        ("Jan 4", |x| {
            Do::Planned(x, chrono::NaiveDate::from_ymd_opt(2027, 1, 4))
        }),
        ("labeled perf", |x| Do::Label(x.into(), "perf".into())),
        ("labeled infra", |x| Do::NewLabel(x, "infra".into())),
        ("Only you can see", |x| Do::Private(x, true)),
        ("Z-56", |x| Do::Relate {
            link: Link::Blocks,
            from: vec!["Z-56".into()],
            to: x,
            remove: false,
        }),
        ("Z-56", |x| Do::Relate {
            link: Link::Duplicate,
            from: x,
            to: vec!["Z-56".into()],
            remove: false,
        }),
        ("belong together", |x| Do::Relate {
            link: Link::Relates,
            from: x,
            to: vec!["Z-56".into()],
            remove: false,
        }),
    ];
    for ids in [&THREE[1..2], &THREE[..]] {
        for (n, (said, make)) in changes.iter().enumerate() {
            let mut ui = Ui::with(|s| {
                s.db.me = "leo".into();
                for id in THREE {
                    let i = s.db.issue_mut(id).unwrap();
                    (i.creator, i.who, i.parent) = ("leo".into(), "leo".into(), String::new());
                    (i.stored, i.labels) = (Stored::Todo, vec![]);
                }
            });
            let before = ui.s().db.clone();
            ui.act(Act::Props(make(
                ids.iter().map(|x| x.to_string()).collect(),
            )));
            assert!(ui.toast().contains(said), "{said}: {}", ui.toast());
            let many = ui.toast().contains("3 issues");
            assert_eq!(many, ids.len() == 3, "{}", ui.toast());
            for id in ids {
                assert!(ui.issue(id) != before.issue(id).unwrap(), "{n} {id}");
            }
            ui.undo();
            assert!(ui.s().db == before, "{n}: {said}");
        }
    }
}

#[test]
fn everything_is_a_row_too() {
    let mut s = State::mock();
    s.db.me = "leo".into();
    let today = s.db.timeline.today;
    let i = s.db.issue_mut(ONE).unwrap();
    (i.creator, i.who, i.stored) = ("leo".into(), "leo".into(), Stored::Backlog);
    i.expires = day("Dec 29", today + 2);
    s.db.derive();
    let rows = actions::rows(&s, &On::Issues(vec![ONE.into()]));
    let opens = |kind: &Kind| {
        rows.iter()
            .any(|r| matches!(&r.act, Act::Props(Do::Open(k, _)) if k == kind))
    };
    for kind in [
        Kind::All,
        Kind::Labels,
        Kind::Planned,
        Kind::Milestone,
        Kind::Cycle,
        Kind::Parent,
        Kind::BlockedBy,
        Kind::Blocks,
        Kind::Relates,
        Kind::Duplicate,
    ] {
        assert!(opens(&kind), "{kind:?} is missing");
    }
    let has = |f: fn(&Do) -> bool| rows.iter().any(|r| matches!(&r.act, Act::Props(d) if f(d)));
    assert!(has(|d| matches!(d, Do::Keep(_))));
    assert!(has(|d| matches!(d, Do::Private(_, true))));
    assert!(has(|d| matches!(d, Do::Adding(_))));
}

/// Another language is a third longer. Every name of the sample data grows by more than that.
#[test]
fn a_third_more_text_still_fits_beside_the_list() {
    let long = |s: &str| format!("{s} {}", "mehrundmehr ".repeat(s.len() / 12 + 2));
    let mut ui = Ui::open(|s| {
        let today = s.db.timeline.today;
        for w in s.db.who.iter_mut() {
            w.name = long(&w.name);
        }
        for p in s.db.projects.iter_mut() {
            p.name = long(&p.name);
            for m in &mut p.ms {
                (m.id, m.name) = (m.name.clone(), long(&m.name));
            }
        }
        for c in s.db.cycles.iter_mut() {
            c.name = long(&c.name);
        }
        let names: Vec<String> = ["backend", "security", "ci"].map(long).into();
        s.db.labels = (names.iter())
            .map(|n| Label {
                id: n.clone(),
                name: n.clone(),
                remote: None,
            })
            .collect::<Vec<_>>()
            .into();
        let project = s.db.issue(ONE).unwrap().project.clone();
        let ms = s.db.project(&project).unwrap().ms[0].id.clone();
        let cycle = s.db.cycles.last().unwrap().id.clone();
        s.db.me = "leo".into();
        let i = s.db.issue_mut(ONE).unwrap();
        (i.milestone, i.cycle, i.labels, i.prio) = (ms, cycle, names, 4);
        (i.private, i.creator, i.who) = (true, "leo".into(), "leo".into());
        (i.due, i.expires) = (day("Dec 26", today - 1), day("Dec 29", today + 2));
        i.stored = Stored::Backlog;
        i.blocks = vec!["Z-39".into(), "Z-50".into()];
        i.duplicate = "Z-56".into();
        let titles: Vec<String> = s.db.issues.iter().map(|i| i.title.clone()).collect();
        for (i, title) in s.db.issues.iter_mut().zip(titles) {
            Arc::make_mut(i).title = long(&title);
        }
    });
    let [left, _, width, _] = ui.el("inspector").rect;
    assert_eq!(width, 480.0);
    let mut chips = vec![];
    for key in ui.shown("prop-") {
        let [x, y, w, h] = ui.el(&key).rect;
        assert!(
            x >= left && x + w <= left + width,
            "{key} sticks out: {x} {w}"
        );
        assert!(w >= 20.0 && h >= 20.0, "{key} is squeezed: {w} x {h}");
        chips.push((key, [x, y, w, h]));
    }
    assert!(chips.len() > 8, "{chips:?}");
    for (n, (a, r)) in chips.iter().enumerate() {
        for (b, q) in &chips[n + 1..] {
            let apart = r[0] + r[2] <= q[0]
                || q[0] + q[2] <= r[0]
                || r[1] + r[3] <= q[1]
                || q[1] + q[3] <= r[1];
            assert!(apart, "{a} lies on {b}");
        }
    }
    for kind in [Kind::Labels, Kind::Milestone, Kind::Blocks, Kind::All] {
        ui.ask(kind.clone());
        let [x, y, w, h] = ui.el("props-sheet").rect;
        assert!(
            x >= 0.0 && x + w <= 1440.0 && y >= 0.0 && y + h <= 900.0,
            "{kind:?}"
        );
        for key in ui.shown("choice-") {
            let row = ui.el(&key).rect;
            let fits = row[0] >= x && row[0] + row[2] <= x + w;
            assert!(fits, "{kind:?} {key}: {row:?} in {x} {w}");
        }
        ui.act(Act::CloseOverlay);
        // Until the old window has faded.
        (0..20).for_each(|_| ui.draw());
    }
}

#[test]
fn a_draft_waits_for_its_yes() {
    let mut ui = Ui::with(|_| ());
    let id = ui
        .s()
        .db
        .issues
        .iter()
        .find(|i| i.draft)
        .unwrap()
        .id
        .clone();
    ui.act(Act::Open(id.clone()));
    assert!(!ui.has("prop-more"));
    for kind in [Kind::Labels, Kind::All] {
        ui.act(Act::Props(Do::Open(kind, vec![id.clone()])));
        assert!(ui.s().ov.is_none());
        assert_eq!(ui.toast(), "Approve the draft first.");
    }
}

#[test]
fn no_window_hides_behind_the_bar_of_the_selection() {
    for kind in [Kind::All, Kind::Labels, Kind::Planned, Kind::Blocks] {
        let mut ui = Ui::picked();
        ui.ask(kind.clone());
        let [_, y, _, h] = ui.el("props-sheet").rect;
        let bar = ui.el("capsule").rect;
        assert!(y >= 0.0 && y + h <= bar[1], "{kind:?}: {y} {h} {bar:?}");
    }
}

// ── From the review: everything by key, by click and in Cmd K ──────────────

/// Three issues of one project that has milestones, and nothing on them.
fn alike(s: &mut State) {
    s.db.me = "leo".into();
    for id in THREE {
        let i = s.db.issue_mut(id).unwrap();
        (i.creator, i.who) = ("leo".into(), "leo".into());
        (i.parent, i.duplicate) = (String::new(), String::new());
        (i.project, i.milestone) = ("checkout".into(), String::new());
        (i.prio, i.due, i.stored) = (0, None, Stored::Todo);
        i.labels.clear();
    }
    // Every issue as long as one of them is not picked.
    for i in s.db.issues.iter_mut().map(Arc::make_mut) {
        i.subs.retain(|x| !THREE.contains(&x.as_str()));
        i.blocks.retain(|x| !THREE.contains(&x.as_str()));
    }
}

#[test]
fn cmd_k_sets_every_property_of_one_and_of_many() {
    for ids in [&THREE[1..2], &THREE[..]] {
        let start = |text: &str| {
            let mut ui = Ui::with(alike);
            match ids {
                [one] => ui.act(Act::Open(one.to_string())),
                many => {
                    for id in many {
                        ui.act(Act::Pick(id.to_string()));
                    }
                }
            }
            ui.find(text);
            ui.key(Key::Enter);
            ui
        };
        let all = |ui: &Ui, f: &dyn Fn(&zack_app::model::Issue) -> bool| {
            THREE.iter().all(|id| f(ui.issue(id)) == ids.contains(id))
        };
        let ui = start("backend");
        assert!(all(&ui, &|i| i.labels == ["backend"]));
        // What has more than one value opens its window on the same issues.
        for (text, kind) in [
            ("start date", Kind::Planned),
            ("blocked by", Kind::BlockedBy),
        ] {
            let ui = start(text);
            let Some(Overlay::Props(x)) = &ui.s().ov else {
                panic!("{text} opens nothing");
            };
            assert_eq!((&x.kind, x.ids.len()), (&kind, ids.len()));
        }
    }
}

#[test]
fn the_window_says_why_something_does_not_fit_all() {
    let mut ui = Ui::with(|s| {
        alike(s);
        s.db.issue_mut("Z-50").unwrap().project = "importer".into();
    });
    for id in THREE {
        ui.act(Act::Pick(id.into()));
    }
    ui.ask(Kind::All);
    let e = ui.el("choice-milestone");
    assert!(e.disabled);
    assert_eq!(e.label.unwrap(), "Milestone, Different projects");
    assert_eq!(ui.label("choice-project"), "Project, Mixed");
    // A press on it does nothing, and a sub-issue is for one alone.
    ui.click("choice-milestone");
    assert!(matches!(&ui.s().ov, Some(Overlay::Props(x)) if x.kind == Kind::All));
    assert!(!ui.has("choice-sub") && !ui.has("choice-parent"));
    // Nothing of that is in Cmd K, because there is no dead entry in it.
    let rows = actions::rows(ui.s(), &On::Issues(THREE.map(String::from).into()));
    let dead = |r: &actions::Row| matches!(r.act, Act::Props(Do::Open(Kind::Milestone, _)));
    assert!(!rows.iter().any(dead));
}

/// The list and the open issue can be two different ones.
#[test]
fn a_window_names_the_issue_it_is_for() {
    let mut ui = Ui::with(|_| ());
    ui.act(Act::Pick("Z-39".into()));
    ui.act(Act::Open(ONE.into()));
    ui.ask(Kind::Labels);
    assert_eq!(ui.window(), "Labels, Z-39");
    ui.key(Key::Escape);
    ui.click("prop-more");
    assert_eq!(ui.window(), "Properties, Z-40");
    let texts: Vec<_> = ui.0.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(texts.contains(&"Z-40".into()));
}

#[test]
fn a_window_closes_with_the_last_issue_it_is_for() {
    let mut ui = Ui::with(|_| ());
    for id in THREE {
        ui.act(Act::Pick(id.into()));
    }
    ui.ask(Kind::Labels);
    let gone = |ui: &mut Ui, ids: &[&str]| {
        ui.0.update(|s, tx| {
            s.db.issues.retain(|i| !ids.contains(&i.id.as_str()));
            s.poll(tx.clock(), tx);
            s.props_tidy();
        });
        ui.draw();
    };
    gone(&mut ui, &THREE[..2]);
    assert_eq!(ui.window(), "Labels, Z-50");
    gone(&mut ui, &THREE[2..]);
    assert!(ui.s().ov.is_none());
    let before = ui.s().db.clone();
    ui.keys("4");
    assert!(ui.s().db == before, "a late key goes nowhere");
}

#[test]
fn half_a_title_waits_under_its_own_issue() {
    let mut ui = Ui::with(|_| ());
    let text = |ui: &Ui| ui.s().props.sub.text.clone();
    ui.act(Act::Open(ONE.into()));
    ui.click("prop-more");
    ui.click("choice-sub");
    ui.keys("Ask first");
    // No Enter. Another issue, and another half title.
    ui.act(Act::Open("Z-50".into()));
    ui.click("prop-more");
    ui.click("choice-sub");
    assert_eq!(text(&ui), "");
    ui.keys("Later");
    ui.act(Act::Open(ONE.into()));
    assert_eq!(ui.label("sub-add"), "Go on with Ask first, not added yet");
    ui.click("sub-add");
    assert_eq!(text(&ui), "Ask first");
    ui.keys(" of all");
    ui.key(Key::Enter);
    let sub = ui.issue(ONE).subs[0].clone();
    assert_eq!(ui.issue(&sub).title, "Ask first of all");
    // Added, so nothing waits here. The other one still does.
    ui.act(Act::Open("Z-50".into()));
    ui.click("sub-add");
    assert_eq!(text(&ui), "Later");
    ui.act(Act::Open(ONE.into()));
    assert_eq!(ui.label("sub-add"), "Add sub-issue");
}

// ── The customer ───────────────────────────────────────────────────────────

fn firm(s: &State, name: &str) -> RecordId {
    let found = s.db.companies.iter().find(|c| c.name == name);
    RecordId::new(CrmKind::Company, &*found.expect(name).id)
}
fn person(s: &State, alone: bool) -> RecordId {
    let mut all = s.db.contacts.iter();
    let one = all.find(|c| c.companies.is_empty() == alone && !c.private);
    RecordId::new(CrmKind::Contact, &*one.unwrap().id)
}
fn customer(ui: &Ui) -> &str {
    ui.s().customer_name(ui.issue(ONE)).unwrap_or_default()
}

#[test]
fn a_customer_is_found_by_typing_and_goes_back_with_one_undo() {
    let mut ui = Ui::open(bare);
    ui.ask(Kind::All);
    let at = |ui: &Ui, key: &str| ui.el(key).rect[1];
    assert!(at(&ui, "choice-project") < at(&ui, "choice-customer"));
    assert!(at(&ui, "choice-customer") < at(&ui, "choice-due"));
    ui.click("choice-customer");
    ui.keys("vogt fl");
    let rows = ui.shown("choice-");
    assert_eq!(
        rows[0],
        format!("choice-{}", firm(ui.s(), "Vogt Flowers").id)
    );
    assert!(rows.len() > 2, "its people as well: {rows:?}");
    ui.key(Key::Enter);
    assert_eq!(customer(&ui), "Vogt Flowers");
    assert_eq!(ui.label("prop-Customer"), "Customer: Vogt Flowers");
    assert_eq!(ui.toast(), "Customer of Z-40: Vogt Flowers");
    ui.undo();
    assert!(customer(&ui).is_empty() && !ui.has("prop-Customer"));

    // A person brings their firm along, and the firm is what one reads.
    let who = person(ui.s(), false);
    ui.act(Act::Props(Do::Customer(
        vec![ONE.into()],
        Some(who.clone()),
    )));
    let named = ui.s().db.contact(&who.id).unwrap().companies[0].clone();
    assert_eq!(customer(&ui), ui.s().db.company(&named).unwrap().name);
    assert!(ui.issue(ONE).about.contains(&who));
    ui.ask(Kind::Customer);
    assert_eq!(ui.shown("choice-")[0], format!("choice-{}", who.id));
    // Taken away from the same list.
    ui.act(Act::Props(Do::Run(String::new())));
    assert!(ui.issue(ONE).about.is_empty());
}

#[test]
fn a_new_customer_is_one_step() {
    let mut ui = Ui::open(bare);
    let all = |ui: &Ui| (ui.s().db.companies.len(), ui.s().db.deals.len());
    let (firms, deals) = all(&ui);
    ui.ask(Kind::Customer);
    ui.keys("Rosehip Tea");
    assert_eq!(ui.shown("choice-"), ["choice-new"]);
    assert_eq!(ui.label("choice-new"), "New customer “Rosehip Tea”");
    ui.key(Key::Enter);
    assert_eq!(customer(&ui), "Rosehip Tea");
    assert_eq!(all(&ui), (firms + 1, deals + 1));
    let db = &ui.s().db;
    let deal = db.deals.last().unwrap();
    let first = db.open_pipelines().next().unwrap().stages[0].id;
    assert_eq!((&*deal.name, deal.stage), ("Rosehip Tea", first));
    ui.undo();
    assert!(customer(&ui).is_empty());
    assert_eq!(all(&ui), (firms, deals));
    // Who is there already is not made twice.
    ui.ask(Kind::Customer);
    ui.keys("vogt flowers");
    assert!(!ui.has("choice-new"));
}

#[test]
fn a_private_customer_stays_with_private_issues() {
    let hide = |s: &mut State| {
        bare(s);
        let id = firm(s, "Vogt Flowers").id;
        let c = s.db.companies.iter_mut().find(|c| c.id == id).unwrap();
        Arc::make_mut(c).is.scope = zack_proto::Scope::Private;
    };
    let mut ui = Ui::open(hide);
    let hidden = firm(ui.s(), "Vogt Flowers");
    let row = format!("choice-{}", hidden.id);
    ui.ask(Kind::Customer);
    ui.keys("vogt flowers");
    assert!(!ui.has(&row));
    ui.key(Key::Escape);
    ui.act(Act::Props(Do::Private(vec![ONE.into()], true)));
    ui.act(Act::Props(Do::Customer(vec![ONE.into()], Some(hidden))));
    assert_eq!(customer(&ui), "Vogt Flowers");
    // The others would read the name.
    ui.act(Act::Props(Do::Private(vec![ONE.into()], false)));
    assert!(ui.issue(ONE).private);
    // What only one person sees makes only that.
    let new = Do::NewCustomer(vec![ONE.into()], "Quiet".into());
    ui.act(Act::Props(new));
    let c = &ui.s().db.companies.last().unwrap();
    assert_eq!((&*c.name, c.scope), ("Quiet", zack_proto::Scope::Private));
}

#[test]
fn the_chip_opens_the_customer() {
    let mut ui = Ui::open(bare);
    let to = firm(ui.s(), "Vogt Flowers");
    ui.act(Act::Props(Do::Customer(vec![ONE.into()], Some(to.clone()))));
    ui.rest();
    ui.click("prop-Customer");
    let row = ui.s().db.row_of(&to);
    assert_eq!(ui.s().record(), row);
    // What somebody writes down there is for them, until they say otherwise.
    ui.act(Act::New("Call back".into()));
    assert_eq!(ui.label("new-Customer"), "Customer: Vogt Flowers");
    ui.act(Act::Create);
    let db = &ui.s().db;
    let i = db.issues.iter().find(|i| i.title == "Call back").unwrap();
    assert_eq!(ui.s().customer_name(i), Some("Vogt Flowers"));
    ui.act(Act::Crm(zack_app::state::crm::CrmAct::Open(to)));
    ui.act(Act::New("Something else".into()));
    ui.rest();
    ui.click("new-Customer");
    ui.rest();
    assert!(!ui.has("new-Customer") && ui.has("new-title"));
    ui.act(Act::Create);
    let mut all = ui.s().db.issues.iter();
    let i = all.find(|i| i.title == "Something else").unwrap();
    assert!(i.about.is_empty());
}

#[test]
fn a_name_takes_no_room_from_a_row() {
    for width in [960.0, 1100.0, 1440.0] {
        let look = |with: bool, board: bool| {
            let mut ui = Ui::sized((width, 900.0), |s| {
                let r = firm(s, "Copper Kettle Kitchens");
                for i in s.db.issues.iter_mut().map(Arc::make_mut) {
                    i.about = if with { vec![r.clone()] } else { vec![] };
                }
            });
            ui.act(Act::Board(board));
            let all = ui.0.elements();
            let rows: Vec<_> = all
                .iter()
                .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("row-")))
                .map(|e| (e.key.clone(), e.rect))
                .collect();
            let names = ui.shown("customer").len();
            (rows, names)
        };
        for board in [false, true] {
            let (plain, named) = (look(false, board), look(true, board));
            assert_eq!(plain.0, named.0, "{width} {board}");
            assert!(plain.1 == 0 && named.1 > 5, "{width} {board}");
        }
    }
}

#[test]
fn without_contacts_nobody_reads_of_customers() {
    let mut ui = Ui::open(|s| {
        bare(s);
        let to = firm(s, "Vogt Flowers");
        s.db.issue_mut(ONE).unwrap().about = vec![to];
        s.db.crm = false;
    });
    assert!(!ui.has("prop-Customer") && ui.shown("customer").is_empty());
    ui.ask(Kind::All);
    assert!(!ui.has("choice-customer"));
}
