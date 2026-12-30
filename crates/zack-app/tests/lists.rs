//! Groups, lanes, the order set by hand, filters, saved views, and issues that are dragged.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use std::sync::Arc;
use zack_app::actions::{self, On};
use zack_app::model::*;
use zack_app::state::lists::{Aim, By, Do, Group, When};
use zack_app::state::{Act, Overlay, Screen, State};
use zack_app::{keys, views};

const DT: f64 = 1.0 / 60.0;

/// The sample with `n` more issues. Everything a list can be divided by varies.
fn workspace(n: usize) -> State {
    let mut s = State::mock();
    let stored = [
        Stored::Todo,
        Stored::InProgress,
        Stored::Backlog,
        Stored::Done,
        Stored::Todo,
    ];
    let who: Vec<String> = s.db.who.iter().map(|w| w.id.clone()).collect();
    let labels: Vec<String> = s.db.labels.iter().map(|l| l.name.clone()).collect();
    let cycles: Vec<String> = s.db.cycles.iter().map(|c| c.id.clone()).collect();
    let projects: Vec<Project> = s.db.projects.iter().cloned().collect();
    let today = s.db.timeline.today;
    for k in 0..n {
        let id = format!("Z-{}", 1000 + k);
        let mut i = Issue::new(&id, &format!("Issue {k}"), stored[k % 5]);
        if !k.is_multiple_of(7) {
            i.who.clone_from(&who[k % who.len()]);
        }
        if !k.is_multiple_of(11) {
            let p = &projects[k % projects.len()];
            i.project.clone_from(&p.id);
            i.milestone = p.ms.get(k % 3).map_or(String::new(), |m| m.id.clone());
        }
        if k % 4 == 1 {
            i.labels = vec![labels[k % labels.len()].clone()];
        }
        if k % 5 == 2 && !cycles.is_empty() {
            i.cycle.clone_from(&cycles[k % cycles.len()]);
        }
        if k % 10 == 9 {
            i.parent = format!("Z-{}", 1000 + k - 1);
        }
        i.prio = (k % 5) as u8;
        i.due = k.is_multiple_of(3).then(|| Due {
            label: "Dec 30".into(),
            day: today - 10 + (k % 25) as i32,
        });
        s.db.issues.push(Arc::new(i));
    }
    s.db.derive();
    s.apply(Act::Go(Screen::Issues));
    s
}
/// `n` issues with the same priority and status, all in one project.
fn plain(n: usize) -> State {
    let mut s = State::mock();
    s.db.issues.retain(|_| false);
    s.db.inbox.retain(|_| false);
    for k in 1..=n {
        let mut i = Issue::new(&format!("Z-{k}"), &format!("Step {k}"), Stored::Todo);
        i.prio = 2;
        i.who = "leo".into();
        i.project = "checkout".into();
        s.db.issues.push(Arc::new(i));
    }
    s.db.derive();
    s.apply(Act::Go(Screen::Issues));
    s.apply(Act::SortBy(By::Hand));
    s
}
fn ids(s: &State) -> Vec<&str> {
    s.ordered().into_iter().map(|i| i.id.as_str()).collect()
}
fn names(s: &State, on: &On) -> Vec<String> {
    actions::rows(s, on).into_iter().map(|r| r.name).collect()
}

struct Ui(Runtime<State>);
impl Ui {
    fn new(s: State) -> Self {
        let mut rt = Runtime::new(s, views::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        let mut ui = Self(rt);
        ui.settle();
        ui
    }
    fn settle(&mut self) {
        for _ in 0..240 {
            if !self.0.frame(DT) {
                break;
            }
        }
    }
    fn press(&mut self, key: Key, alt: bool) {
        let mods = Mods {
            alt,
            ..Mods::default()
        };
        self.0.key(KeyEvent { key, mods });
        self.settle();
    }
    fn keys(&mut self, text: &str) {
        let all = text.chars();
        all.for_each(|c| self.press(Key::Text(c.into()), false));
    }
    fn run(&mut self, act: impl Into<Act>) {
        let act = act.into();
        self.0.update(|s, tx| s.run(act, tx));
        self.settle();
    }
    fn at(&self, key: &str) -> (f32, f32) {
        self.0.find(key).unwrap_or_else(|| {
            let all = self.0.elements();
            let all: Vec<_> = all.iter().filter_map(|e| e.key.as_deref()).collect();
            panic!("no {key} in {all:?}")
        })
    }
    /// Takes `from` and holds it over the upper or lower quarter of `to`.
    fn hold(&mut self, from: &str, to: &str, low: bool) -> (f32, f32) {
        let (x, y) = self.at(from);
        self.0.pointer_move(x, y);
        self.0.pointer_down(x, y);
        self.0.frame(DT);
        self.0.pointer_move(x + 12.0, y + 6.0);
        self.0.frame(DT);
        let (x, y) = self.at(to);
        let y = if low { y + 9.0 } else { y - 9.0 };
        self.0.pointer_move(x, y);
        self.0.frame(DT);
        (x, y)
    }
    fn drop(&mut self, from: &str, to: &str, low: bool) {
        let (x, y) = self.hold(from, to, low);
        self.0.pointer_up(x, y);
        self.settle();
    }
    fn has(&self, key: &str) -> bool {
        let all = self.0.elements();
        all.iter().any(|e| e.key.as_deref() == Some(key))
    }
    fn s(&self) -> &State {
        &self.0.state
    }
    fn issue(&self, id: &str) -> &Issue {
        self.s().db.issue(id).unwrap()
    }
}

// ── Groups ─────────────────────────────────────────────────────────────────

#[test]
fn every_group_holds_every_issue_once_in_every_order() {
    let mut s = workspace(300);
    for group in By::GROUPS {
        for sort in By::SORTS {
            for lanes in [By::None, By::Who] {
                s.apply(Act::GroupBy(group));
                s.apply(Act::SortBy(sort));
                s.apply(Do::Lanes(lanes).into());
                let groups = s.groups();
                let mut seen: Vec<usize> = groups.iter().flat_map(|g| g.1.clone()).collect();
                seen.sort_unstable();
                let whole: Vec<usize> = (0..s.db.issues.len()).collect();
                assert_eq!(seen, whole, "{group:?} {sort:?} {lanes:?}");
                for (g, list) in &groups {
                    let fits = |n: &usize| s.group_of(&s.db.issues[*n]) == *g;
                    assert!(list.iter().all(fits), "{group:?}: {g:?}");
                }
            }
        }
    }
}

#[test]
fn a_group_inside_a_group_stands_together_and_can_be_shut() {
    let mut s = workspace(200);
    s.apply(Act::GroupBy(By::Project));
    s.apply(Do::Lanes(By::Priority).into());
    for (_, list) in s.groups() {
        let prio = |n: &usize| s.db.issues[*n].prio;
        assert!(list.iter().map(prio).is_sorted_by(|a, b| a >= b));
    }
    let all = s.ordered().len();
    let urgent = s.ordered().iter().filter(|i| i.prio == 4).count();
    s.apply(Do::Lane(Group::Priority(4)).into());
    assert_eq!(s.ordered().len(), all - urgent);
    assert!(s.ordered().iter().all(|i| i.prio != 4));
}

#[test]
fn sub_issues_stand_under_their_parent() {
    let mut s = workspace(100);
    s.apply(Act::GroupBy(By::None));
    s.apply(Do::Nest(true).into());
    let list = s.groups().remove(0).1;
    let depths = s.depths(&list);
    let mut seen = 0;
    for (k, n) in list.iter().enumerate() {
        let i = &s.db.issues[*n];
        if i.parent.is_empty() || s.db.issue(&i.parent).is_none() {
            assert_eq!(depths[k], 0);
            continue;
        }
        seen += 1;
        assert!(depths[k] > 0, "{}", i.id);
        let up = list[..k]
            .iter()
            .rposition(|n| s.db.issues[*n].id == i.parent);
        assert!(depths[up.unwrap() + 1..k].iter().all(|d| *d >= depths[k]));
    }
    assert!(seen >= 10);
}

// ── The order by hand ──────────────────────────────────────────────────────

#[test]
fn a_row_is_dragged_to_its_place_and_undo_takes_it_back() {
    let mut ui = Ui::new(plain(6));
    assert_eq!(ids(ui.s()), ["Z-1", "Z-2", "Z-3", "Z-4", "Z-5", "Z-6"]);
    ui.drop("row-Z-5", "row-Z-2", false);
    assert_eq!(ids(ui.s()), ["Z-1", "Z-5", "Z-2", "Z-3", "Z-4", "Z-6"]);
    assert_eq!(ui.issue("Z-2").position, 0.0, "only what moved is written");
    ui.drop("row-Z-1", "row-Z-6", true);
    assert_eq!(ids(ui.s()), ["Z-5", "Z-2", "Z-3", "Z-4", "Z-6", "Z-1"]);
    ui.run(Act::Undo { sure: false });
    assert_eq!(ids(ui.s()), ["Z-1", "Z-5", "Z-2", "Z-3", "Z-4", "Z-6"]);
}

#[test]
fn a_place_can_be_halved_for_ever() {
    let mut s = plain(3);
    for _ in 0..200 {
        let last = ids(&s)[2].to_string();
        let to = ids(&s)[1].to_string();
        let mut want: Vec<String> = ids(&s).iter().map(|x| x.to_string()).collect();
        want.swap(1, 2);
        s.apply(Do::Put(vec![last], vec![], Some((to, false))).into());
        assert_eq!(ids(&s), want);
        assert!(s.db.issues.iter().all(|i| i.position.is_finite()));
    }
}

#[test]
fn the_keys_move_everything_that_is_marked() {
    let mut ui = Ui::new(plain(5));
    for id in ["Z-2", "Z-3"] {
        ui.run(Act::Pick(id.into()));
    }
    ui.press(Key::Down, true);
    assert_eq!(ids(ui.s()), ["Z-1", "Z-4", "Z-2", "Z-3", "Z-5"]);
    ui.press(Key::Down, true);
    ui.press(Key::Down, true);
    assert_eq!(ids(ui.s()), ["Z-1", "Z-4", "Z-5", "Z-2", "Z-3"]);
    ui.press(Key::Up, true);
    assert_eq!(ids(ui.s()), ["Z-1", "Z-4", "Z-2", "Z-3", "Z-5"]);
    assert_eq!(ui.s().sel.len(), 2);
    // In another order there is no place to move to, and it says so.
    ui.run(Act::SortBy(By::Title));
    let before = ids(ui.s()).join(" ");
    ui.press(Key::Down, true);
    assert_eq!(ids(ui.s()).join(" "), before);
    assert!(ui.s().toast.as_ref().unwrap().text.contains("manual order"));
}

#[test]
fn the_keys_move_what_is_marked_in_every_group() {
    let mut s = plain(4);
    for id in ["Z-3", "Z-4"] {
        s.db.issue_mut(id).unwrap().prio = 4;
    }
    s.apply(Act::GroupBy(By::Priority));
    let mut ui = Ui::new(s);
    let before = ["Z-3", "Z-4", "Z-1", "Z-2"];
    assert_eq!(ids(ui.s()), before);
    for id in ["Z-4", "Z-2"] {
        ui.run(Act::Pick(id.into()));
    }
    ui.press(Key::Up, true);
    assert_eq!(ids(ui.s()), ["Z-4", "Z-3", "Z-2", "Z-1"]);
    ui.run(Act::Undo { sure: false });
    assert_eq!(ids(ui.s()), before);
}

// ── Dragging between groups ────────────────────────────────────────────────

#[test]
fn an_issue_is_dragged_to_another_group_of_any_kind() {
    for (by, from, to) in [
        (By::Priority, Group::Priority(2), Group::Priority(4)),
        (By::Who, Group::Who("leo".into()), Group::Who("mara".into())),
        (By::Who, Group::Who("leo".into()), Group::Who("".into())),
        (
            By::Label,
            Group::Label("".into()),
            Group::Label("ci".into()),
        ),
        (
            By::Status,
            Group::Status(St::Todo),
            Group::Status(St::Working),
        ),
        (
            By::Milestone,
            Group::Milestone("".into()),
            Group::Milestone("m-launch".into()),
        ),
    ] {
        let mut s = plain(4);
        s.apply(Do::Put(vec!["Z-4".into()], vec![to.clone()], None).into());
        s.apply(Act::GroupBy(by));
        assert!(s.holds(&to, s.db.issue("Z-4").unwrap()), "{to:?}");
        let mut ui = Ui::new(s);
        assert!(ui.s().holds(&from, ui.issue("Z-1")));
        ui.drop("row-Z-1", &format!("group-{}", to.key()), false);
        assert!(ui.s().holds(&to, ui.issue("Z-1")), "{by:?}");
        assert!(ui.s().holds(&from, ui.issue("Z-2")));
        ui.run(Act::Undo { sure: false });
        assert!(ui.s().holds(&from, ui.issue("Z-1")), "undo {by:?}");
    }
}

#[test]
fn everything_marked_goes_along_as_one_step() {
    let mut s = plain(5);
    s.apply(Act::Priority(vec!["Z-5".into()], 4));
    s.apply(Act::GroupBy(By::Priority));
    let mut ui = Ui::new(s);
    for id in ["Z-1", "Z-3"] {
        ui.run(Act::Pick(id.into()));
    }
    ui.drop("row-Z-3", "row-Z-5", true);
    let urgent = |ui: &Ui| -> Vec<String> {
        let all = ui.s().ordered().into_iter().filter(|i| i.prio == 4);
        all.map(|i| i.id.clone()).collect()
    };
    assert_eq!(urgent(&ui), ["Z-5", "Z-1", "Z-3"]);
    ui.run(Act::Undo { sure: false });
    assert_eq!(urgent(&ui), ["Z-5"]);
}

#[test]
fn a_place_that_refuses_does_not_light_up() {
    let mut s = plain(3);
    s.db.issue_mut("Z-1").unwrap().private = true;
    s.db.issue_mut("Z-3").unwrap().who = "mara".into();
    s.apply(Act::GroupBy(By::Who));
    let mut ui = Ui::new(s);
    let (x, y) = ui.hold("row-Z-1", "group-Who(\"mara\")", false);
    assert!(ui.s().lists.aim.is_none());
    ui.0.pointer_up(x, y);
    ui.settle();
    assert_eq!(ui.issue("Z-1").who, "leo");
    // A sub-issue stays in the project of its parent.
    let mut s = plain(2);
    s.db.issue_mut("Z-2").unwrap().parent = "Z-1".into();
    for id in ["Z-1", "Z-2"] {
        s.lift = Some(id.into());
        assert!(!s.may_drop(&Aim {
            to: vec![Group::Project("import".into())],
            at: None,
        }));
    }
}

#[test]
fn an_issue_can_be_dropped_on_a_project_in_the_sidebar() {
    let mut ui = Ui::new(plain(3));
    ui.drop("row-Z-1", "nav-project-importer", false);
    assert_eq!(ui.issue("Z-1").project, "importer");
}

/// A side and a closed milestone belong to the project it leaves, by drag as by menu.
#[test]
fn what_belongs_to_the_old_project_stays_there() {
    let mut s = plain(2);
    for id in ["Z-1", "Z-2"] {
        let i = s.db.issue_mut(id).unwrap();
        (i.sided, i.side) = (true, Side::Sales);
        i.milestone = "closed long ago".into();
    }
    let to = vec![Group::Project("infra".into())];
    assert!(!s.db.project("infra").unwrap().product);
    s.apply(Do::Put(vec!["Z-1".into()], to, None).into());
    s.apply(Act::Move(vec!["Z-2".into()], "infra".into()));
    for id in ["Z-1", "Z-2"] {
        let i = s.db.issue(id).unwrap();
        assert_eq!(i.project, "infra", "{id}");
        assert!(!i.sided && i.milestone.is_empty(), "{id}");
    }
}

// ── The board ──────────────────────────────────────────────────────────────

#[test]
fn a_board_has_rows_and_a_card_changes_both_at_once() {
    let mut s = plain(4);
    s.db.issue_mut("Z-4").unwrap().who = "mara".into();
    s.db.issue_mut("Z-3").unwrap().stored = Stored::InProgress;
    s.db.derive();
    s.apply(Act::Board(true));
    s.apply(Do::Lanes(By::Who).into());
    let mut ui = Ui::new(s);
    ui.at("group-Who(\"leo\")");
    ui.at("group-Who(\"mara\")");
    assert!(ui.has("row-Z-1") && ui.has("row-Z-4"));
    // To Working of Mara: the cell under the column, beside the card that is there.
    let (x, _) = ui.at("row-Z-3");
    let (from, y) = ui.at("row-Z-1");
    let (_, to) = ui.at("row-Z-4");
    ui.0.pointer_move(from, y);
    ui.0.pointer_down(from, y);
    ui.0.frame(DT);
    ui.0.pointer_move(from + 12.0, y);
    ui.0.frame(DT);
    ui.0.pointer_move(x, to);
    ui.0.frame(DT);
    ui.0.pointer_up(x, to);
    ui.settle();
    let i = ui.issue("Z-1");
    assert_eq!((i.st, i.who.as_str()), (St::Working, "mara"));
    ui.run(Act::Undo { sure: false });
    let i = ui.issue("Z-1");
    assert_eq!((i.st, i.who.as_str()), (St::Todo, "leo"));
}

#[test]
fn a_column_can_be_hidden_and_comes_back() {
    let mut ui = Ui::new(workspace(40));
    ui.run(Act::Board(true));
    assert!(ui.has("cards-Backlog"));
    let hide = names(ui.s(), &On::Group(Group::Status(St::Backlog)));
    assert!(hide.contains(&"Hide column".to_string()), "{hide:?}");
    ui.run(Do::Hide(Group::Status(St::Backlog)));
    assert!(!ui.has("cards-Backlog") && ui.has("col-Backlog"));
    assert!(ui.s().ordered().iter().all(|i| i.st != St::Backlog));
    ui.run(Act::Fold(Group::Status(St::Backlog)));
    assert!(ui.has("cards-Backlog"));
}

// ── Filters and views ──────────────────────────────────────────────────────

#[test]
fn the_parts_of_a_filter_combine() {
    let mut s = workspace(300);
    let f = Filter {
        prio: vec![4, 3],
        project: vec!["checkout".into(), "import".into()],
        due: Some(Soon::Overdue),
        ..Filter::default()
    };
    s.apply(Act::SetFilter(f.into()));
    assert!(!s.ordered().is_empty());
    for i in s.ordered() {
        assert!(i.prio >= 3 && ["checkout", "import"].contains(&&*i.project));
        assert!(i.due.is_some());
    }
    // Each part goes away on its own.
    let parts = s.filter_parts();
    assert_eq!(parts.len(), 3);
    let few = s.ordered().len();
    for p in parts {
        s.apply(Act::SetFilter(p.rest.into()));
        assert!(s.ordered().len() > few, "{}", p.name);
    }
}

#[test]
fn a_view_has_a_name_a_picture_and_its_own_look() {
    let mut ui = Ui::new(workspace(60));
    ui.run(Act::FilterBy(5));
    ui.run(Act::GroupBy(By::Project));
    ui.run(Act::Board(true));
    ui.run(Do::Form(None));
    assert!(matches!(ui.s().ov, Some(Overlay::ViewForm)));
    ui.0.update(|s, _| s.lists.form.name = rune::TextEdit::new("Hot"));
    ui.run(Do::Icon("bolt"));
    ui.run(Do::Private(true));
    assert!(
        ui.s().ov.is_some(),
        "the dialog stays while it is filled in"
    );
    ui.press(Key::Enter, false);
    assert!(ui.s().ov.is_none());
    let v = ui.s().saved().unwrap().clone();
    assert_eq!((&*v.name, &*v.icon, v.private), ("Hot", "bolt", true));

    // The lists everybody has keep their own look.
    ui.run(Act::View("All".into()));
    ui.run(Act::GroupBy(By::Status));
    ui.run(Act::Board(false));
    ui.run(Act::View(v.id.clone()));
    assert!(ui.s().is_board() && !ui.s().strayed());
    assert_eq!(ui.s().shape().group, By::Project);

    // A change stays here until somebody saves it.
    ui.run(Act::SortBy(By::Newest));
    assert!(ui.s().strayed() && ui.has("update-view"));
    ui.run(Do::Reset(v.id.clone()));
    assert!(!ui.s().strayed());
    ui.run(Act::SortBy(By::Newest));
    ui.run(Do::Update(v.id.clone()));
    assert!(!ui.s().strayed());
    assert_eq!(ui.s().saved().unwrap().shape.sort, By::Newest);
    ui.run(Do::Drop(v.id.clone()));
    assert!(ui.s().saved().is_none() && ui.s().view == "All");
    ui.run(Act::Undo { sure: false });
    assert!(ui.s().db.views.iter().any(|x| x.id == v.id));
}

/// Somebody else took the view back for themselves and gave it a new filter while the form was open.
#[test]
fn the_form_of_a_view_changes_only_what_was_changed_in_it() {
    let mut ui = Ui::new(workspace(60));
    let id = ui.s().db.views[0].id.clone();
    let theirs = |ui: &mut Ui, name: &str| {
        let (id, name) = (id.clone(), name.to_string());
        ui.0.update(move |s, _| {
            let v = s.db.views.iter_mut().find(|v| v.id == id).unwrap();
            (v.name, v.private, v.filter.prio) = (name, true, vec![1]);
        });
    };
    let now = |ui: &Ui| {
        ui.s()
            .db
            .views
            .iter()
            .find(|v| v.id == id)
            .cloned()
            .unwrap()
    };
    assert!(!now(&ui).private);

    ui.run(Do::Form(Some(id.clone())));
    theirs(&mut ui, "Theirs");
    ui.run(Do::Icon("bolt"));
    ui.press(Key::Enter, false);
    let v = now(&ui);
    assert_eq!((&*v.name, &*v.icon, v.private), ("Theirs", "bolt", true));
    assert_eq!(v.filter.prio, [1]);

    ui.run(Do::Form(Some(id.clone())));
    ui.0.update(|s, _| s.lists.form.name = rune::TextEdit::new("Mine"));
    theirs(&mut ui, "Theirs again");
    ui.press(Key::Enter, false);
    assert!(ui.s().ov.is_some());
    assert_eq!(now(&ui).name, "Theirs again");
    ui.press(Key::Enter, false);
    let v = now(&ui);
    assert_eq!((&*v.name, v.private), ("Mine", true));
}

#[test]
fn the_form_of_a_view_comes_back_as_it_was_left() {
    let mut ui = Ui::new(workspace(60));
    ui.run(Act::FilterBy(5));
    ui.run(Do::Form(None));
    ui.0.update(|s, _| s.lists.form.name = rune::TextEdit::new("Hot"));
    ui.run(Do::Private(true));
    ui.run(Act::Palette);
    ui.run(Act::CloseOverlay);
    // Another list is another view.
    let first = ui.s().filter.clone();
    ui.run(Act::ClearFilter);
    ui.run(Do::Form(None));
    assert_ne!(ui.s().lists.form.name.text, "Hot");
    ui.run(Act::CloseOverlay);
    ui.run(Act::SetFilter(first.clone().into()));
    ui.run(Do::Form(None));
    let form = &ui.s().lists.form;
    assert_eq!((&*form.name.text, form.private), ("Hot", true));
    ui.press(Key::Enter, false);
    let v = ui.s().saved().unwrap();
    assert_eq!((&*v.name, v.private, &v.filter), ("Hot", true, &first));
}

#[test]
fn what_is_active_can_be_kept_as_a_view() {
    let mut s = workspace(100);
    s.apply(Act::View("Active".into()));
    let shown: Vec<String> = ids(&s).iter().map(|x| x.to_string()).collect();
    s.apply(Act::SaveView);
    assert!(s.saved().is_some());
    assert_eq!(ids(&s), shown);
}

// ── Cmd K and right-click ──────────────────────────────────────────────────

#[test]
fn cmd_k_knows_the_values_of_the_actions_and_everything_by_name() {
    let mut ui = Ui::new(workspace(0));
    let find = |ui: &mut Ui, words: &str| -> Vec<String> {
        ui.0.update(|s, _| s.query = rune::TextEdit::new(words));
        let all = ui.s().results();
        all.into_iter().flatten().map(|r| r.text).collect()
    };
    for (words, want) in [
        ("priority high", "Priority: High"),
        ("assign mara", "Assign to: Mara"),
        ("status done", "Status: Done"),
        ("group by milestone", "Group by milestone"),
        ("checkout agents", "Checkout agents"),
        ("mara", "Issues of Mara"),
        ("backend", "backend"),
        ("webhooks", "Webhooks verified, Checkout"),
    ] {
        let found = find(&mut ui, words);
        assert!(found.iter().any(|f| f == want), "{words}: {found:?}");
    }
    let id = ui.s().meant();
    ui.run(Act::Palette);
    ui.keys("priority urg");
    ui.press(Key::Enter, false);
    assert_eq!(ui.issue(&id).prio, 4);
}

#[test]
fn a_right_click_has_actions_on_everything() {
    let ui = Ui::new(workspace(20));
    let s = ui.s();
    for on in [
        On::Issues(vec!["Z-38".into()]),
        On::Issues(vec!["Z-38".into(), "Z-42".into()]),
        On::Project("checkout".into()),
        On::Page("payments".into()),
        On::Customers(vec!["lena".into()]),
        On::View("Agent drafts".into()),
        On::Agent("claude-macbook".into()),
        On::Person("mara".into()),
        On::Group(Group::Status(St::Todo)),
        On::Group(Group::Due(When::Never)),
    ] {
        let all = names(s, &on);
        assert!(!all.is_empty(), "{on:?}");
        let mut once = all.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), all.len(), "{on:?}: {all:?}");
    }
    let many = names(s, &On::Issues(vec!["Z-38".into(), "Z-42".into()]));
    assert!(many.contains(&"Archive 2 issues".to_string()));
}

#[test]
fn all_of_a_group_inside_a_group_leaves_the_other_groups_alone() {
    let mut s = workspace(100);
    s.apply(Act::GroupBy(By::Project));
    s.apply(Do::Lanes(By::Who).into());
    let in_both = |s: &State, p: &str| {
        let all = s.ordered().into_iter();
        let all = all.filter(|i| i.project == p && i.who == "mara" && !i.draft);
        all.map(|i| i.id.clone()).collect::<Vec<_>>()
    };
    let (here, there) = (in_both(&s, "checkout"), in_both(&s, "importer"));
    assert!(!here.is_empty() && !there.is_empty());
    let cell = On::Cell(Group::Project("checkout".into()), Group::Who("mara".into()));
    let all = actions::rows(&s, &cell).into_iter();
    let mut all = all.filter(|r| r.name == "Select all here");
    s.apply(all.next().unwrap().act);
    let mut marked: Vec<_> = s.sel.iter().cloned().collect();
    let mut want = here.clone();
    marked.sort();
    want.sort();
    assert_eq!(marked, want);
    s.apply(Do::Archive(marked).into());
    assert!(in_both(&s, "checkout").is_empty());
    assert_eq!(in_both(&s, "importer"), there);
}

#[test]
fn many_issues_are_archived_as_one_step() {
    let mut ui = Ui::new(plain(4));
    let two = vec!["Z-1".to_string(), "Z-2".to_string()];
    ui.run(Do::Archive(two));
    assert_eq!(ids(ui.s()), ["Z-3", "Z-4"]);
    ui.run(Act::Undo { sure: false });
    assert_eq!(ids(ui.s()), ["Z-1", "Z-2", "Z-3", "Z-4"]);
}

/// What an agent can ask for and no menu here offers is shown, and counts.
#[test]
fn a_filter_of_an_agent_is_shown_and_applied() {
    let mut s = plain(5);
    s.db.issue_mut("Z-1").unwrap().blocks = vec!["Z-2".into()];
    s.db.issue_mut("Z-3").unwrap().subs = vec!["Z-4".into()];
    s.db.issue_mut("Z-4").unwrap().parent = "Z-3".into();
    s.db.issue_mut("Z-5").unwrap().sided = true;
    s.db.derive();
    let mut show = |f: Filter| {
        s.apply(Act::SetFilter(f.into()));
        assert_eq!(s.filter_parts().len(), 1);
        ids(&s).join(" ")
    };
    let f = Filter::default;
    assert_eq!(
        show(Filter {
            ready: Some(true),
            ..f()
        }),
        "Z-1 Z-4 Z-5"
    );
    assert_eq!(
        show(Filter {
            ready: Some(false),
            ..f()
        }),
        "Z-2 Z-3"
    );
    assert_eq!(
        show(Filter {
            parent: Some("Z-3".into()),
            ..f()
        }),
        "Z-4"
    );
    let side = Some(Side::Product);
    assert_eq!(show(Filter { side, ..f() }), "Z-5");
}

// ── What it costs ──────────────────────────────────────────────────────────

/// A key at 5,000 issues draws what it draws at 50, however the list is divided.
#[test]
fn five_thousand_issues_draw_what_fifty_do() {
    type Look = fn(&mut State);
    let looks: [(&str, Look); 5] = [
        ("list", |_| ()),
        ("groups in groups", |s| {
            s.apply(Act::GroupBy(By::Project));
            s.apply(Do::Lanes(By::Who).into());
        }),
        ("nested", |s| s.apply(Do::Nest(true).into())),
        ("board", |s| s.apply(Act::Board(true))),
        ("board with rows", |s| {
            s.apply(Act::Board(true));
            s.apply(Do::Lanes(By::Project).into());
        }),
    ];
    let mut table = String::new();
    let mut worst = vec![];
    for (name, look) in looks {
        let [few, many] = [200, 5000].map(|n| {
            let mut s = workspace(n);
            look(&mut s);
            let mut ui = Ui::new(s);
            let (mut elements, mut times) = (0, vec![]);
            for _ in 0..10 {
                let start = std::time::Instant::now();
                let mods = Mods::default();
                let key = Key::Down;
                ui.0.key(KeyEvent { key, mods });
                ui.0.frame(DT);
                times.push(start.elapsed().as_secs_f64() * 1000.0);
                elements = elements.max(ui.0.elements().len());
            }
            times.sort_by(f64::total_cmp);
            table += &format!("{name}, {n}: {elements} elements, {:.1} ms\n", times[5]);
            elements
        });
        if many > few * 3 / 2 {
            worst.push(name);
        }
    }
    eprintln!("{table}");
    assert!(worst.is_empty(), "{worst:?}\n{table}");
}

/// A letter in the window of the labels, with everything marked. It takes far less than looking each
/// of them up in the whole list.
#[test]
fn a_letter_costs_one_look_at_each_marked_issue() {
    use zack_app::state::props::{Do as Prop, Kind};
    let mut s = workspace(5000);
    let all: Vec<_> = s.order();
    s.sel = all.iter().cloned().collect();
    s.apply(Prop::Open(Kind::Labels, all.clone()).into());
    let Some(Overlay::Props(x)) = s.ov.clone() else {
        panic!("no window")
    };
    s.props.find = rune::TextEdit::new("e");
    let time = |work: &dyn Fn() -> usize| {
        let start = std::time::Instant::now();
        assert!(work() > 0);
        start.elapsed().as_secs_f64() * 1000.0
    };
    let rows = (0..9).map(|_| time(&|| s.sheet_rows(&x).len()));
    let rows = rows.fold(f64::MAX, f64::min);
    let each = time(&|| all.iter().filter_map(|id| s.db.issue(id)).count());
    eprintln!("labels of 5000 issues: {rows:.2} ms, one search for each: {each:.2} ms");
    assert!(rows * 3.0 < each, "{rows} ms, {each} ms");
}

// ── Customers ──────────────────────────────────────────────────────────────

/// Z-1 for a firm, Z-2 for somebody who works there, Z-3 for another firm, Z-4 for nobody.
fn sales() -> (State, [String; 2], String) {
    let mut s = plain(4);
    let db = &s.db;
    let mut people = db.contacts.iter();
    let who = people.find(|c| !c.companies.is_empty()).unwrap();
    let (firm, who) = (who.companies[0].clone(), who.id.clone());
    let mut others = db.companies.iter().filter(|c| c.id != firm);
    let other = others.next().unwrap().id.clone();
    for (id, kind, to) in [
        ("Z-1", CrmKind::Company, &firm),
        ("Z-2", CrmKind::Contact, &who),
        ("Z-3", CrmKind::Company, &other),
    ] {
        s.db.issue_mut(id).unwrap().about = vec![RecordId::new(kind, to)];
    }
    (s, [firm, other], who)
}
#[test]
fn a_filter_asks_for_customers() {
    let (mut s, [firm, other], who) = sales();
    let mut asked = |f: Filter| {
        s.apply(Act::SetFilter(f.into()));
        ids(&s).join(" ")
    };
    let has = |yes| Filter {
        customer: Some(yes),
        ..Filter::default()
    };
    let of = |all: &[&String]| Filter {
        customers: all.iter().map(|id| id.to_string()).collect(),
        ..Filter::default()
    };
    assert_eq!(asked(has(true)), "Z-1 Z-2 Z-3");
    assert_eq!(asked(has(false)), "Z-4");
    assert_eq!(asked(of(&[&firm])), "Z-1 Z-2");
    assert_eq!(asked(of(&[&who])), "Z-2");
    assert_eq!(asked(of(&[&who, &other])), "Z-2 Z-3");

    // By mouse, and the chip says it.
    let (s, ..) = sales();
    let mut ui = Ui::new(s);
    ui.run(Act::FilterBy(11));
    let Some(Overlay::Menu(m)) = &ui.s().ov else {
        panic!("no menu")
    };
    let words: Vec<_> = m.items.iter().map(|i| i.text.clone()).collect();
    assert_eq!(words[..2], ["Has a customer", "Without a customer"]);
    assert_eq!(words.len(), 4, "only who has an issue: {words:?}");
    let (first, name) = (m.items[2].act.clone(), words[2].clone());
    ui.run(first);
    let parts = ui.s().filter_parts();
    assert_eq!(parts[0].name, format!("Customer: {name}"));
}
#[test]
fn a_drag_gives_an_issue_to_another_customer() {
    let (mut s, [firm, other], _) = sales();
    s.apply(Act::GroupBy(By::Customer));
    let groups = s.groups();
    assert_eq!(groups.len(), 3);
    assert_eq!(groups.last().unwrap().0, Group::Customer(String::new()));
    let mut ui = Ui::new(s);
    let to = Group::Customer(other.clone());
    ui.drop("row-Z-1", &format!("group-{}", to.key()), false);
    assert!(ui.s().holds(&to, ui.issue("Z-1")));
    ui.run(Act::Undo { sure: false });
    assert!(ui.s().holds(&Group::Customer(firm), ui.issue("Z-1")));
    let nobody = Group::Customer(String::new());
    ui.run(Do::Put(vec!["Z-3".into()], vec![nobody], None));
    assert!(ui.issue("Z-3").about.is_empty());
    // A new issue of the group is for its customer.
    ui.run(Act::Undo { sure: false });
    ui.run(Do::New(to));
    assert_eq!(
        ui.s().draft.about,
        [RecordId::new(CrmKind::Company, &other)]
    );

    // Everybody would read the name of one that is private.
    let (mut s, [_, other], _) = sales();
    let c = s.db.companies.iter_mut().find(|c| c.id == other).unwrap();
    Arc::make_mut(c).is.scope = zack_proto::Scope::Private;
    s.lift = Some("Z-1".into());
    let aim = |to| Aim {
        to: vec![to],
        at: None,
    };
    assert!(!s.may_drop(&aim(Group::Customer(other))));
}
