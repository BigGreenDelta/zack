//! Every way to an action leads to the same place, and no way leads nowhere.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use zack_app::model::*;
use zack_app::state::{Act, ContactAct, Overlay, PTab, Prop, Screen, State};
use zack_app::{keys, views};

struct Ui(Runtime<State>);
impl Ui {
    fn new() -> Self {
        Self::of(State::mock(), 1440.0, 900.0)
    }
    fn of(s: State, w: f32, h: f32) -> Self {
        let mut rt = Runtime::new(s, views::view, (w, h), Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        rt.enable_key_warnings();
        rt.frame(0.0);
        rt.frame(0.5);
        Self(rt)
    }
    fn press(&mut self, key: Key, mods: Mods) {
        self.0.key(KeyEvent { key, mods });
        self.0.frame(1.0 / 60.0);
    }
    fn key(&mut self, key: Key) {
        self.press(key, Mods::default());
    }
    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            let shift = c.is_uppercase();
            let mods = Mods {
                shift,
                ..Mods::default()
            };
            self.press(Key::Text(c.to_string()), mods);
        }
    }
    fn palette(&mut self, what: &str) {
        let mods = Mods {
            cmd: true,
            ..Mods::default()
        };
        self.press(Key::Command('k'), mods);
        self.0.frame(0.0);
        self.keys(what);
        assert_eq!(self.label("pal-0"), what);
        self.key(Key::Enter);
    }
    fn click(&mut self, key: &str) {
        let at = self.0.find(key);
        let (x, y) = at.unwrap_or_else(|| panic!("{key} is not on screen"));
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.0.frame(1.0 / 60.0);
    }
    fn run(&mut self, act: Act) {
        self.0.update(|s, tx| s.run(act, tx));
        self.0.frame(0.0);
    }
    fn has(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }
    fn label(&self, key: &str) -> String {
        let all = self.0.elements();
        let e = all.iter().find(|e| e.key.as_deref() == Some(key));
        e.and_then(|e| e.label.clone()).unwrap_or_default()
    }
    fn rect(&self, key: &str) -> [f32; 4] {
        let all = self.0.elements();
        let e = all.iter().find(|e| e.key.as_deref() == Some(key));
        e.unwrap_or_else(|| panic!("{key} is not drawn")).rect
    }
    /// The key of what has focus.
    fn focus(&self) -> String {
        let all = self.0.elements();
        let e = all.iter().find(|e| e.focused && e.key.is_some());
        e.and_then(|e| e.key.clone()).unwrap_or_default()
    }
    fn tab_to(&mut self, key: &str) {
        for _ in 0..90 {
            if self.focus() == key {
                return;
            }
            self.key(Key::Tab);
        }
        panic!("Tab never comes to {key}");
    }
    fn s(&self) -> &State {
        &self.0.state
    }
}

#[test]
fn an_empty_screen_takes_every_key() {
    // Nothing waits, nothing is planned: a new workspace after its first minute.
    let mut db = State::mock().db;
    db.inbox.clear();
    db.quiet.clear();
    db.issues.clear();
    db.contacts.clear();
    db.derive();
    let mut s = State::mock();
    s.replace_db(db);
    let mut ui = Ui::of(s, 1440.0, 900.0);
    for go in ["gi", "gm", "ga", "gp", "gv", "gw", "gk"] {
        ui.keys(go);
        for key in [Key::Up, Key::Down, Key::Left, Key::Right, Key::Enter] {
            ui.key(key);
        }
        ui.keys("jkx speaehr12");
        ui.key(Key::Escape);
        ui.key(Key::Escape);
    }
}

#[test]
fn view_keys_work_in_an_empty_list() {
    let mut s = State::mock();
    s.db.issues.clear();
    let mut ui = Ui::of(s, 1440.0, 900.0);
    ui.keys("ga");
    let board = ui.s().board;
    ui.keys("v");
    assert_ne!(ui.s().board, board);
    ui.keys("v");
    assert_eq!(ui.s().board, board);
    ui.keys("f");
    assert!(ui.has("menu"), "the filter menu opens");
    ui.key(Key::Escape);
    ui.keys("gmv");
    assert_ne!(ui.s().board, board, "My Issues has the same key");
}

#[test]
fn a_command_does_the_same_from_the_palette() {
    let mut ui = Ui::new();
    ui.palette("Copy connect prompt");
    let copied = ui.0.copy_request.as_deref().map(str::to_string);
    assert_eq!(copied, Some(ui.s().connect_prompt()));

    // From another screen, and from inside a project.
    ui.keys("gi");
    ui.palette("Open roadmap");
    let at = |ui: &Ui| (ui.s().screen, ui.s().ptab, ui.s().proj.clone());
    assert_eq!(at(&ui), (Screen::Projects, PTab::Roadmap, None));
    let first = ui.s().db.projects[0].id.clone();
    ui.run(Act::ProjectTab(PTab::Overview));
    ui.run(Act::OpenProject(first));
    ui.palette("Open roadmap");
    assert_eq!(at(&ui), (Screen::Projects, PTab::Roadmap, None));
}

#[test]
fn every_list_that_picks_has_the_bar() {
    let mut ui = Ui::new();
    let project = ui.s().db.issues.iter().find(|i| !i.project.is_empty());
    let project = project.unwrap().project.clone();
    let lists: [&[Act]; 4] = [
        &[Act::Go(Screen::Issues)],
        &[Act::Go(Screen::My)],
        &[Act::Go(Screen::Projects), Act::ProjectTab(PTab::Cycles)],
        &[Act::OpenProject(project)],
    ];
    for way in lists {
        way.iter().for_each(|a| ui.run(a.clone()));
        assert!(!ui.has("capsule"), "{way:?}");
        let row = ui.s().order()[0].clone();
        ui.run(Act::Pick(row));
        for b in ["bulk-Status", "bulk-Who", "bulk-Priority", "bulk-Project"] {
            assert!(ui.has(b), "{b} after {way:?}");
        }
        ui.click("bulk-Priority");
        assert!(ui.has("menu"));
        ui.key(Key::Escape);
        ui.run(Act::Unselect);
        assert!(!ui.has("capsule"));
    }
}

#[test]
fn a_key_is_shared_with_one_named_agent() {
    let mut ui = Ui::new();
    ui.keys("gk");
    ui.run(Act::VaultTab(true));
    let l = ui.s().db.leases[0].clone();
    let before = ui.s().db.leases.len();
    ui.click(&format!("extend-{}", l.id));
    let Some(Overlay::Menu(m)) = &ui.s().ov else {
        panic!("sharing asks with whom")
    };
    let names: Vec<_> = m.items.iter().map(|i| i.text.clone()).collect();
    assert!(!names.is_empty() && names.iter().all(|n| !n.starts_with(&l.who)));
    ui.key(Key::Enter);
    let s = ui.s();
    assert_eq!(s.db.leases.len(), before + 1);
    let new = s.db.leases.last().unwrap().clone();
    assert!(names[0].starts_with(&new.who));
    assert_eq!((&new.key, new.min), (&l.key, l.min));
    assert!(!ui.has(&format!("extend-{}", new.id)), "only the first one");
    // No undo brings it back or takes it, and it ends with what it came from.
    ui.keys("z");
    assert_eq!(ui.s().db.leases.len(), before + 1);
    ui.run(Act::Revoke(l.id));
    assert_eq!(ui.s().db.leases.len(), before - 1);
}

#[test]
fn a_closed_workspace_only_offers_the_way_back() {
    let mut s = State::mock();
    s.db = Db::empty();
    s.locked = Some("Not signed in. Run zack connect again.".into());
    s.queued = 3;
    let mut ui = Ui::of(s, 1440.0, 900.0);
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    ui.keys("c");
    assert!(ui.s().ov.is_none());
    ui.press(Key::Command('k'), cmd);
    assert!(ui.s().ov.is_none());
    ui.keys("gpz");
    assert_eq!(ui.s().screen, Screen::Inbox);
    ui.run(Act::DraftMenu(Prop::Priority));
    assert!(ui.s().ov.is_none());
    let words = ui.0.accessibility_json().to_string();
    assert!(words.contains("3 changes are kept on this device"));
    // How the window looks is nobody's workspace.
    ui.keys("V");
    assert!(ui.has("theme-popover"));
    ui.key(Key::Escape);
    ui.click("reconnect");
    assert!(ui.has("connect-command"));
}

#[test]
fn many_projects_scroll_and_the_rest_of_the_sidebar_stays() {
    let mut s = State::mock();
    let one = s.db.projects[0].clone();
    for n in 0..40 {
        let mut p = one.clone();
        p.id = format!("more-{n}");
        p.name = format!("Project {n}");
        s.db.projects.push(p);
    }
    let mut ui = Ui::of(s, 1000.0, 600.0);
    let fixed = |ui: &Ui| {
        let all = ui.0.elements();
        let names = ["My Issues", "All Issues", "Projects", "Views"];
        let mut foot = 0.0f32;
        for name in names.into_iter().chain(["Wiki & Memory"]) {
            let e = all
                .iter()
                .find(|e| e.role == "button" && e.label.as_deref() == Some(name));
            let [_, y, _, h] = e.unwrap_or_else(|| panic!("{name} is not drawn")).rect;
            assert!(
                h > 20.0 && y >= foot && y + h <= 600.0,
                "{name} at {y}, {h}"
            );
            foot = y + h;
        }
        let list = all
            .iter()
            .find(|e| e.key.as_deref() == Some("nav-projects"));
        list.expect("the projects scroll").rect
    };
    let [_, top, _, h] = fixed(&ui);
    assert!(h > 60.0, "{h} left for the projects");
    // The open project is always in sight, wherever it was opened.
    for id in ["more-39", "more-0", "more-20"] {
        ui.run(Act::OpenProject(id.into()));
        for _ in 0..60 {
            ui.0.frame(1.0 / 60.0);
        }
        let [_, y, _, row] = ui.rect(&format!("nav-project-{id}"));
        assert!(y >= top - 0.5 && y + row <= top + h + 0.5, "{id} at {y}");
        fixed(&ui);
    }
}

#[test]
fn a_menu_stands_over_its_dialog() {
    let issue: fn(&mut Ui) = |ui| ui.keys("c");
    let project: fn(&mut Ui) = |ui| ui.run(Act::NewProject);
    let props = [
        (Prop::Priority, issue),
        (Prop::Project, issue),
        (Prop::Who, issue),
        (Prop::Lead, project),
        (Prop::Target, project),
    ];
    for (p, open) in props {
        let key = format!("new-{p:?}");
        // With the pointer: the cursor stays in the title.
        let mut ui = Ui::new();
        open(&mut ui);
        ui.0.frame(0.0);
        ui.keys("Ship it");
        ui.click(&key);
        assert!(ui.has("dialog") && ui.has("menu"), "{key}");
        ui.key(Key::Escape);
        assert!(ui.has("dialog") && !ui.has("menu"), "{key}");
        ui.keys(" now");
        assert_eq!(ui.s().draft.title.text(), "Ship it now", "{key}");
        // With the keyboard: back to the control that asked.
        ui.tab_to(&key);
        ui.key(Key::Enter);
        assert!(ui.has("dialog") && ui.has("menu"), "{key}");
        ui.key(Key::Enter);
        assert!(ui.has("dialog") && !ui.has("menu"), "{key}");
        assert_eq!(ui.focus(), key);
        ui.key(Key::Escape);
        assert!(!ui.has("dialog"), "{key}");
    }
}

/// Where Tab can be, as `(scene, what opens it)`.
fn scenes() -> Vec<(&'static str, Vec<Act>)> {
    let s = State::mock();
    let (contact, project) = {
        let c = &s.db.contacts[0];
        (c.id.clone(), c.project.clone())
    };
    let contacts = |a: ContactAct| {
        let tab = Act::Contact(ContactAct::Tab(true));
        vec![Act::OpenProject(project.clone()), tab, Act::Contact(a)]
    };
    let mut all = vec![
        ("inbox", vec![Act::Go(Screen::Inbox)]),
        ("my issues", vec![Act::Go(Screen::My)]),
        ("issues", vec![Act::Go(Screen::Issues)]),
        ("board", vec![Act::Go(Screen::Issues), Act::Board(true)]),
        ("projects", vec![Act::Go(Screen::Projects)]),
        ("project", vec![Act::OpenProject(project.clone())]),
        ("views", vec![Act::Go(Screen::Views)]),
        ("wiki", vec![Act::Go(Screen::Wiki)]),
        ("agents", vec![Act::Go(Screen::Agents)]),
        ("vault", vec![Act::Go(Screen::Agents), Act::VaultTab(true)]),
        ("contacts", contacts(ContactAct::Board(false))),
        ("contact board", contacts(ContactAct::Board(true))),
        ("contact", contacts(ContactAct::Open(contact))),
        ("theme", vec![Act::ThemePicker]),
        ("new issue", vec![Act::New(String::new())]),
        ("new project", vec![Act::NewProject]),
        ("connect", vec![Act::Connect]),
        ("shortcuts", vec![Act::Shortcuts]),
        ("team", vec![Act::Team]),
        (
            "issue",
            vec![Act::Go(Screen::Issues), Act::Open("Z-42".into())],
        ),
    ];
    for tab in [PTab::Roadmap, PTab::Cycles] {
        let name = if tab == PTab::Roadmap {
            "roadmap"
        } else {
            "cycles"
        };
        all.push((name, vec![Act::Go(Screen::Projects), Act::ProjectTab(tab)]));
    }
    all
}

#[test]
fn tab_reaches_every_control_and_every_list_once() {
    const ROLES: [&str; 7] = [
        "button", "link", "tab", "checkbox", "switch", "radio", "combobox",
    ];
    const LISTS: [&str; 5] = ["groups", "board", "contacts", "contact-board", "inbox-list"];
    for (name, way) in scenes() {
        let mut ui = Ui::new();
        way.into_iter().for_each(|a| ui.run(a));
        for _ in 0..60 {
            ui.0.frame(1.0 / 60.0);
        }
        let all = ui.0.elements();
        let list = |e: &rune::ElementInfo| e.key.as_deref().is_some_and(|k| LISTS.contains(&k));
        let lists: Vec<_> = all
            .iter()
            .filter(|e| list(e))
            .map(|e| e.path.clone())
            .collect();
        for e in all.iter().filter(|e| !e.inert && !e.disabled && !e.exiting) {
            // What stands in a list belongs to the row under the cursor and has a key there.
            let inside = lists.iter().any(|l| e.path.starts_with(&format!("{l}/")));
            assert!(
                e.focusable || inside || !ROLES.contains(&e.role),
                "{name}: no Tab for {:?} {:?}, {}",
                e.key,
                e.label,
                e.path
            );
        }
        // Once around, and every stop is seen.
        let mut seen: Vec<String> = vec![];
        loop {
            ui.key(Key::Tab);
            for _ in 0..30 {
                ui.0.frame(1.0 / 60.0);
            }
            let all = ui.0.elements();
            let at = all
                .iter()
                .filter(|e| e.focused)
                .max_by_key(|e| e.path.len());
            let at = at.unwrap_or_else(|| panic!("{name}: Tab lost its way after {seen:?}"));
            if seen.contains(&at.path) {
                break;
            }
            let [x, y, w, h] = at.rect;
            assert!(
                w > 0.0 && h > 0.0 && x < 1440.0 && y < 900.0 && x + w > 0.0 && y + h > 0.0,
                "{name}: {:?} has focus out of sight at {:?}",
                at.label,
                at.rect
            );
            seen.push(at.path.clone());
            assert!(seen.len() < 90, "{name}: {seen:#?}");
        }
        assert!(seen.len() > 1, "{name}: {seen:?}");
        for l in lists {
            assert!(seen.contains(&l), "{name}: Tab never comes to {l}");
        }
    }
}

#[test]
fn focus_goes_back_to_what_opened_a_layer() {
    let mut ui = Ui::new();
    ui.keys("ga");
    // The drawer gives it back to the list it lies over.
    ui.tab_to("groups");
    ui.key(Key::Enter);
    assert!(ui.s().open.is_some());
    while ui.focus() == "groups" {
        ui.key(Key::Tab);
    }
    ui.key(Key::Escape);
    ui.0.frame(0.5);
    assert!(ui.s().open.is_none());
    assert_eq!(ui.focus(), "groups");
    // Return on the list is for its row, and J goes on from there.
    let cur = ui.s().cur.clone();
    ui.keys("j");
    assert_ne!(ui.s().cur, cur);

    // The question before a key is revoked, and back.
    ui.keys("gk");
    ui.run(Act::VaultTab(true));
    let ids: Vec<_> = ui.s().db.leases.iter().map(|l| l.id.clone()).collect();
    let key = format!("revoke-{}", ids[0]);
    ui.tab_to(&key);
    ui.key(Key::Enter);
    ui.0.frame(0.0);
    assert_eq!(ui.focus(), "keep");
    ui.key(Key::Enter);
    ui.0.frame(0.0);
    assert_eq!(ui.focus(), key);
    assert_eq!(ui.s().db.leases.len(), ids.len());
}
