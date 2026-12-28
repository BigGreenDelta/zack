//! A menu changes only what it stands at, and a key only reaches what the last frame drew. The same
//! window as for the questions: real keys, news at the worst moment, every write that leaves the app.
use super::shown::Desk;
use super::*;
use crate::model::{Filter, Lease, Remote, Side, Stage};
use crate::state::{Overlay, Prop, Screen};
use rune::Key;

const LOST: &str = "no longer here";
const OTHER: &str = "just changed";
const UNDRAWN: &str = "not in sight yet";
const UNSEEN: &str = "out of sight";

impl Desk {
    /// All Issues with 80 more to do than fit, and the contacts of a project.
    fn issues(board: bool) -> Self {
        let mut d = Self::new("i1");
        d.sync(|db| {
            for n in 0..80 {
                let mut i = Issue::new(
                    &format!("Z-{}", 200 + n),
                    &format!("More work {n}"),
                    Stored::Todo,
                );
                i.project = "checkout".into();
                db.issues.push(i);
            }
            let first = db.contacts[0].clone();
            for n in 0..80 {
                let mut c = first.clone();
                (c.id, c.name) = (format!("c{n}"), format!("Person {n:02}"));
                (c.stage, c.project) = (Stage::Lead, "checkout".into());
                db.contacts.push(c);
            }
            let known = |id: &str| {
                Some(Remote {
                    id: id.into(),
                    rev: "1".into(),
                })
            };
            db.issues.iter_mut().for_each(|i| i.remote = known(&i.id));
            db.contacts.iter_mut().for_each(|c| c.remote = known(&c.id));
        });
        d.act(Act::Go(Screen::Issues));
        d.act(Act::Board(board));
        d.wait(0.5);
        d.sent();
        d
    }
    fn act(&mut self, a: Act) {
        self.ui.update(|s, tx| {
            s.pointer = false;
            tx.instant();
            s.run(a, tx);
        });
        self.next(1.0 / 60.0);
    }
    /// The cursor goes there, as with the arrow keys.
    fn at(&mut self, id: &str) {
        let id = id.to_string();
        self.ui.update(|s, tx| {
            tx.instant();
            let kind = if s.on_contacts() { "contact" } else { "row" };
            tx.scroll_into_view(format!("{kind}-{id}"));
            if s.on_contacts() {
                s.contacts.cur = id;
            } else {
                s.cur = id;
            }
        });
        self.wait(0.0);
    }
    fn pane(&mut self, key: &str, y: f32) {
        let key = key.to_string();
        self.ui.update(|_, tx| {
            tx.instant();
            tx.scroll_to_y(key, y);
        });
        self.wait(0.0);
    }
    fn title(&self) -> &str {
        match &self.ui.state.ov {
            Some(Overlay::Menu(m)) => &m.title,
            _ => "",
        }
    }
    /// What was written, and to what.
    fn writes(&mut self) -> Vec<(String, String)> {
        let id = |v: Value| v["id"].as_str().unwrap_or_default().to_string();
        self.sent().into_iter().map(|(o, v)| (o, id(v))).collect()
    }
    fn wrote(&mut self, op: &str, ids: &[&str]) {
        let want: Vec<_> = ids.iter().map(|i| (op.into(), i.to_string())).collect();
        assert_eq!(self.writes(), want);
    }
    /// What a screen reader hears of a row.
    fn heard(&self, id: &str) -> String {
        let issue = self.ui.state.db.issue(id).unwrap();
        let name = format!("{id} {}, {}", issue.title, issue.st.name());
        let all = self.ui.accessibility_json().to_string();
        let at = all.find(&name).unwrap_or_else(|| panic!("no {name}"));
        let from = all[..at].rfind('{').unwrap();
        let to = at + all[at..].find('}').unwrap();
        all[from..to].to_string()
    }
    fn selected(&self) -> Vec<&str> {
        self.ui.state.sel.iter().map(String::as_str).collect()
    }
}
fn issue<'a>(db: &'a mut Db, id: &str) -> &'a mut Issue {
    db.issue_mut(id).unwrap()
}

#[test]
fn a_menu_changes_what_is_marked_and_stands_there() {
    for board in [true, false] {
        let mut d = Desk::issues(board);
        d.at("Z-200");
        d.keys("x");
        for _ in 0..5 {
            d.key(Key::Down);
        }
        assert_eq!(d.ui.state.cur, "Z-205");
        let (marked, other) = (d.heard("Z-200"), d.heard("Z-205"));
        assert!(marked.contains("\"selected\""), "{marked}");
        assert!(other.contains("\"unselected\""), "{other}");
        d.keys("p");
        assert_eq!(d.title(), "Priority, Z-200");
        let menu = d.ui.find("menu").unwrap();
        let bar = d.ui.find("capsule").unwrap();
        assert!(
            (menu.0 - bar.0).abs() < 300.0 && menu.1 > 400.0,
            "{menu:?} {bar:?}"
        );
        d.keys("1");
        d.wrote("issue.update", &["Z-200"]);
        assert!(d.selected().is_empty());

        // Two of them, and the title says so.
        d.keys("x");
        d.key(Key::Down);
        d.keys("xp");
        assert_eq!(d.title(), "Priority, 2 issues");
        d.enter();
        d.wrote("issue.update", &["Z-205", "Z-206"]);

        // Nothing is marked: the row under the cursor.
        d.keys("s");
        assert_eq!(d.title(), "Status, Z-206");
        d.keys("3");
        d.wrote("issue.transition", &["Z-206"]);
    }
}

#[test]
fn a_menu_goes_with_its_target() {
    let gone = |d: &mut Db| d.issues.retain(|i| i.id != "Z-200");
    let moved = |d: &mut Db| {
        let i = issue(d, "Z-200");
        (i.stored, i.st) = (Stored::Backlog, St::Backlog);
    };
    let done = |d: &mut Db| {
        let i = issue(d, "Z-200");
        (i.stored, i.st) = (Stored::Done, St::Done);
    };
    let ranked = |d: &mut Db| issue(d, "Z-200").prio = 4;
    let given = |d: &mut Db| issue(d, "Z-200").who = "jonas".into();
    type Case = (&'static str, fn(&mut Db), &'static str);
    let cases: [Case; 7] = [
        ("s", gone, LOST),
        ("s", moved, OTHER),
        ("p", ranked, OTHER),
        ("a", given, OTHER),
        // Done is folded, so nobody can see it any more.
        ("p", done, LOST),
        ("a", done, LOST),
        ("p", gone, LOST),
    ];
    for board in [true, false] {
        for (n, (menu, news, why)) in cases.into_iter().enumerate() {
            for key in [Key::Text("2".into()), Key::Enter] {
                let what = format!("case {n}, board {board}, {key:?}");
                let mut d = Desk::issues(board);
                d.at("Z-200");
                d.keys(menu);
                assert!(d.title().ends_with("Z-200"), "{what}");
                // The key is on its way when the news arrive.
                d.down(key.clone());
                d.sync(news);
                d.next(1.0 / 60.0);
                assert_eq!(d.writes(), [], "{what}");
                assert_eq!(d.title(), "", "{what}");
                assert!(d.toast().contains(why), "{what}: {}", d.toast());
                assert!(
                    d.ui.state.open.is_none() && d.ui.state.ov.is_none(),
                    "{what}"
                );
            }
        }
    }

    // The next key was meant for the menu, the one after that is for the list.
    let mut d = Desk::issues(false);
    d.at("Z-200");
    d.keys("s");
    d.sync(moved);
    d.wait(0.0);
    d.enter();
    assert!(d.ui.state.open.is_none());
    d.at("Z-201");
    d.enter();
    assert_eq!(d.ui.state.open.as_deref(), Some("Z-201"));

    // One of several is enough.
    let mut d = Desk::issues(true);
    d.at("Z-200");
    d.keys("x");
    d.key(Key::Down);
    d.keys("xs");
    d.down(Key::Text("2".into()));
    d.sync(gone);
    d.next(1.0 / 60.0);
    assert_eq!(d.writes(), []);
    assert_eq!(d.selected(), ["Z-201"]);

    // News about anything else leave it open.
    let mut d = Desk::issues(false);
    d.at("Z-200");
    d.keys("p");
    d.sync(|db| {
        issue(db, "Z-200").title = "Renamed".into();
        issue(db, "Z-201").prio = 4;
    });
    d.wait(0.0);
    d.keys("1");
    d.wrote("issue.update", &["Z-200"]);
}

#[test]
fn a_menu_nobody_can_see_takes_no_key() {
    // Both keys in one frame: the menu was never drawn.
    let mut d = Desk::issues(false);
    d.at("Z-200");
    d.down(Key::Text("s".into()));
    d.down(Key::Text("4".into()));
    d.next(1.0 / 60.0);
    assert_eq!(d.writes(), []);
    d.keys("4");
    d.wrote("issue.transition", &["Z-200"]);

    // Its row is scrolled away. The digit only brings it back.
    for board in [false, true] {
        let mut d = Desk::issues(board);
        let pane = if board { "cards-Todo" } else { "issues" };
        d.at("Z-200");
        d.keys("p");
        d.pane(pane, 5000.0);
        d.keys("1");
        assert_eq!(d.writes(), [], "board {board}");
        assert!(d.toast().contains(UNDRAWN), "{}", d.toast());
        d.wait(0.0);
        d.keys("1");
        d.wrote("issue.update", &["Z-200"]);
    }

    // S on a row that is out of sight brings it into view, then the menu takes a key.
    let mut d = Desk::issues(false);
    d.at("Z-200");
    d.pane("issues", 5000.0);
    d.keys("p");
    d.wait(0.0);
    d.keys("1");
    d.wrote("issue.update", &["Z-200"]);
}

#[test]
fn contacts_follow_the_same_rule() {
    for board in [false, true] {
        let open = || {
            let mut d = Desk::issues(false);
            d.act(Act::OpenProject("checkout".into()));
            d.act(Act::Contact(ContactAct::Tab(true)));
            d.act(Act::Contact(ContactAct::Board(board)));
            d.wait(0.5);
            d.sent();
            d.at("c3");
            d
        };
        // News push it far down while its menu is open. Both stay in sight.
        let mut d = open();
        d.keys("s");
        assert_eq!(d.title(), "Stage, Person 03");
        d.sync(|db| {
            let first = db.contact("c3").unwrap().clone();
            for n in 0..60 {
                let mut c = first.clone();
                (c.id, c.name) = (format!("a{n}"), format!("Another {n:02}"));
                db.contacts.insert(0, c);
            }
        });
        d.wait(0.0);
        assert!(d.ui.find("contact-c3").is_some(), "board {board}");
        d.keys("3");
        d.wrote("contact.save", &["c3"]);

        for (menu, news) in [
            (
                "s",
                (|c: &mut Contact| c.stage = Stage::Won) as fn(&mut Contact),
            ),
            ("a", |c| c.owner = "nobody".into()),
            ("s", |c| c.stage = Stage::Lost),
        ] {
            let mut d = open();
            d.keys(menu);
            assert!(!d.title().is_empty());
            d.down(Key::Text("2".into()));
            d.sync(|db| news(db.contact_mut("c3").unwrap()));
            d.next(1.0 / 60.0);
            assert_eq!(d.writes(), []);
            assert_eq!(d.title(), "");
        }

        // Enter on a contact nobody can see only shows it. Not on the board: scrolling one of its
        // columns stops debug builds of Rune fe9b5cf with "clean span own mismatch".
        if board {
            continue;
        }
        let mut d = open();
        d.pane("contacts", 600.0);
        d.enter();
        assert!(d.ui.state.contacts.open.is_none());
        assert!(d.toast().contains(UNSEEN));
        d.wait(0.0);
        d.enter();
        assert_eq!(d.ui.state.contacts.open.as_deref(), Some("c3"));
    }
}

#[test]
fn a_key_acts_only_on_a_row_in_view() {
    for board in [false, true] {
        let pane = if board { "cards-Todo" } else { "issues" };
        for key in [Key::Enter, Key::Text(" ".into()), Key::Text("x".into())] {
            let mut d = Desk::issues(board);
            d.at("Z-200");
            d.pane(pane, 5000.0);
            let idle = |d: &Desk| {
                let s = &d.ui.state;
                s.open.is_none() && s.ov.is_none() && s.sel.is_empty()
            };
            d.key(key.clone());
            assert!(idle(&d), "{key:?}");
            assert!(d.toast().contains(UNSEEN), "{}", d.toast());
            d.wait(0.0);
            d.key(key.clone());
            assert!(!idle(&d), "{key:?}");
        }
    }

    // A new filter starts at the top, and the cursor with it.
    let mut d = Desk::issues(false);
    d.at("Z-279");
    d.keys("f14");
    d.wait(0.0);
    let cur = d.ui.state.cur.clone();
    d.enter();
    let open = d.ui.state.open.clone();
    assert_eq!(open.as_deref(), Some(cur.as_str()), "{}", d.toast());
}

#[test]
fn nothing_stays_marked_that_nobody_sees() {
    let marked = |board| {
        let mut d = Desk::issues(board);
        d.at("Z-200");
        d.keys("x");
        assert_eq!(d.selected(), ["Z-200"]);
        d
    };
    let high = Filter {
        high: true,
        ..Default::default()
    };
    for act in [
        Act::Fold(St::Todo),
        Act::SetFilter(high),
        Act::View("Active".into()),
        Act::Go(Screen::My),
        Act::Go(Screen::Inbox),
        Act::OpenPage("payments".into()),
        Act::OpenProject("importer".into()),
    ] {
        let mut d = marked(false);
        d.act(act.clone());
        let s = &d.ui.state;
        assert!(s.sel.is_empty(), "{act:?}");
        assert!(!s.is_list() || s.cur != "Z-200", "{act:?}");
    }
    // The board shows the same column, so it stays.
    let mut d = marked(false);
    d.act(Act::Board(true));
    assert_eq!(d.selected(), ["Z-200"]);
    // Somebody else finishes it.
    d.sync(|db| {
        let i = issue(db, "Z-200");
        (i.stored, i.st) = (Stored::Done, St::Done);
    });
    assert!(d.selected().is_empty());

    // The cursor stays at its place, and the next menu is for a row that is there.
    let mut d = Desk::issues(false);
    d.at("Z-205");
    d.sync(|db| db.issues.retain(|i| i.id != "Z-205"));
    assert_eq!(d.ui.state.cur, "Z-206");

    // On the page of a project the selection has its bar too.
    let mut d = Desk::issues(false);
    d.act(Act::OpenProject("checkout".into()));
    d.act(Act::Side(Side::Product));
    d.at("Z-200");
    d.keys("xp");
    d.wait(0.0);
    d.keys("1");
    d.wrote("issue.update", &["Z-200"]);
}

#[test]
fn a_menu_in_the_inspector_is_for_the_issue_it_shows() {
    let mut d = Desk::issues(false);
    d.at("Z-200");
    d.keys("x");
    d.key(Key::Down);
    d.enter();
    assert_eq!(d.ui.state.open.as_deref(), Some("Z-201"));
    d.wait(0.5);
    d.click("prop-Priority");
    assert_eq!(d.title(), "Priority, Z-201");
    d.wait(0.5);
    d.keys("1");
    d.wrote("issue.update", &["Z-201"]);
}

#[test]
fn menus_without_a_row_keep_working() {
    // From the dialog for a new issue and back.
    let mut d = Desk::issues(false);
    d.act(Act::New(String::new()));
    d.wait(0.5);
    d.click(&format!("new-{:?}", Prop::Priority));
    d.wait(0.5);
    d.keys("1");
    assert_eq!(d.ui.state.draft.prio, 4, "{}", d.toast());
    assert!(matches!(d.ui.state.ov, Some(Overlay::NewIssue)));

    // Access that ends while its menu is open.
    let mut d = Desk::issues(false);
    d.sync(|db| {
        let mut l: Lease = db.leases[0].clone();
        l.id = "lease".into();
        db.leases = vec![l];
        for a in &mut db.agents {
            a.target = Some(json!({"agent": a.id}));
        }
    });
    d.act(Act::Go(Screen::Agents));
    d.act(Act::Extend("lease".into()));
    assert_eq!(d.title(), "Extend to");
    d.down(Key::Text("1".into()));
    d.sync(|db| db.leases.clear());
    d.next(1.0 / 60.0);
    assert_eq!(d.writes(), []);
    assert_eq!(d.title(), "");
}

#[test]
fn a_result_is_meant_by_name_not_by_place() {
    let ask = |typed: &str| {
        let mut d = Desk::issues(false);
        d.act(Act::Palette);
        d.wait(0.0);
        d.keys(typed);
        d
    };
    let add = |db: &mut Db, id: &str, title: &str| {
        db.issues.insert(0, Issue::new(id, title, Stored::Todo));
    };
    // The news and Enter wait together. Somebody else's new issue is first now.
    let mut d = ask("more work 4");
    assert_eq!(d.marked(), Some(0));
    d.down(Key::Enter);
    d.sync(|db| add(db, "Z-900", "More work 4 and 5"));
    d.next(1.0 / 60.0);
    assert_eq!(d.ui.state.open.as_deref(), Some("Z-204"));

    // One frame later the mark went down with its row, and a click takes the row it is on.
    let mut d = ask("more work 4");
    d.sync(|db| add(db, "Z-900", "More work 4 and 5"));
    d.wait(0.0);
    assert_eq!(d.marked(), Some(1));
    d.click("pal-Open(\"Z-204\")");
    assert_eq!(d.ui.state.open.as_deref(), Some("Z-204"));

    // A pointer that rests marks nothing by itself, one that moves does.
    let mut d = ask("more work 4");
    let (x, y) = d.ui.find("pal-Open(\"Z-214\")").unwrap();
    d.ui.pointer_move(x, y);
    d.wait(0.0);
    assert_eq!(d.marked(), Some(1));
    d.sync(|db| add(db, "Z-900", "More work 4 and 5"));
    d.wait(0.0);
    assert_eq!(d.marked(), Some(2));
    d.enter();
    assert_eq!(d.ui.state.open.as_deref(), Some("Z-214"));

    // It went away: Enter runs nothing until something is marked again.
    let mut d = ask("more work 4");
    d.down(Key::Enter);
    d.sync(|db| db.issues.retain(|i| i.id != "Z-204"));
    d.next(1.0 / 60.0);
    d.wait(0.0);
    d.enter();
    assert_eq!(d.ui.state.open, None);
    assert!(d.toast().contains("result is no longer here"));
    assert_eq!(d.marked(), None);
    d.key(Key::Down);
    assert_eq!(d.marked(), Some(0));
    d.enter();
    assert_eq!(d.ui.state.open.as_deref(), Some("Z-214"));

    // Every result has a name of its own, with nothing typed too.
    for typed in ["", "a", "o"] {
        let ids = ask(typed).ui.state.result_ids();
        let all: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(all.len(), ids.len(), "{ids:?}");
    }
}

#[test]
fn a_press_beside_the_box_of_a_card_picks_and_never_opens() {
    let mut d = Desk::issues(true);
    d.at("Z-200");
    d.keys("x");
    d.wait(0.0);
    let (x, y) = d.ui.find("pick-Z-201").unwrap();
    for (dx, dy) in [(-13.0, -13.0), (13.0, -13.0), (-13.0, 13.0), (13.0, 13.0)] {
        d.click_at(x + dx, y + dy);
        assert_eq!(d.selected(), ["Z-200", "Z-201"], "{dx} {dy}");
        d.click_at(x + dx, y + dy);
        assert_eq!(d.selected(), ["Z-200"], "{dx} {dy}");
        assert_eq!(d.ui.state.open, None);
    }
}
