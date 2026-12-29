//! The customers of a team: their one place in the sidebar, the list and the board by stage with a
//! pointer and a keyboard, and that all of it is gone where a team does not use it.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
use zack_app::state::crm_lists::{Do, Tab};
use zack_app::state::lists::Group;
use zack_app::state::{Act, Overlay, PalItem, Screen, State};
use zack_app::{keys, views};
use zack_proto::parts::Part;

const DT: f64 = 1.0 / 60.0;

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
    fn s(&self) -> &State {
        &self.0.state
    }
    fn run(&mut self, act: Act) {
        self.0.update(|s, tx| s.run(act, tx));
        self.settle();
    }
    fn key(&mut self, key: Key) {
        let mods = Mods::default();
        self.0.key(KeyEvent { key, mods });
        self.settle();
    }
    fn keys(&mut self, text: &str) {
        let all = text.chars();
        all.for_each(|c| self.key(Key::Text(c.into())));
    }
    fn has(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }
    fn at(&self, key: &str) -> (f32, f32) {
        let at = self.0.find(key);
        at.unwrap_or_else(|| panic!("{key} is not on screen"))
    }
    fn click(&mut self, key: &str) {
        let (x, y) = self.at(key);
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.settle();
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.0.pointer_move(from.0, from.1);
        self.0.pointer_down(from.0, from.1);
        for n in 1..=8 {
            let part = n as f32 / 8.0;
            let at = |a: f32, b: f32| a + (b - a) * part;
            self.0.pointer_move(at(from.0, to.0), at(from.1, to.1));
            self.0.frame(DT);
        }
        self.0.pointer_up(to.0, to.1);
        self.settle();
    }
    fn lists(&mut self, act: Do) {
        self.run(Act::Crm(CrmAct::Lists(act)));
    }
    /// The customers of the whole team.
    fn customers(board: bool) -> Self {
        let mut ui = Self::new(State::mock());
        ui.run(Act::Go(Screen::Customers));
        ui.run(Act::Board(board));
        ui
    }
    /// The IDs in this group, from above.
    fn ids(&self, n: usize) -> Vec<String> {
        let (s, all) = (self.s(), self.s().groups());
        let ids = all[n].1.iter().map(|at| s.row_at(*at).unwrap().into());
        ids.collect()
    }
    fn panel(&self) -> bool {
        self.has("inspector")
    }
    fn stage(&self, kind: StageKind) -> Id {
        let all = &self.s().db.pipelines[0].stages;
        all.iter().find(|x| x.kind == kind).unwrap().id
    }
    fn deal(&self, id: &str) -> &Deal {
        self.s().db.deal(id).unwrap()
    }
}
fn company(s: &State) -> RecordId {
    RecordId::new(CrmKind::Company, &*s.db.companies[0].id)
}
fn stage(id: impl ToString) -> Group {
    Group::Stage(id.to_string())
}

#[test]
fn customers_have_one_line_and_its_keys() {
    let mut ui = Ui::new(State::mock());
    let top = |key: &str| ui.at(key).1;
    let order = ["nav-Projects", "nav-Customers", "nav-Views"].map(top);
    assert!(order.is_sorted(), "{order:?}");
    ui.keys("gc");
    assert_eq!(ui.s().screen, Screen::Customers);
}

#[test]
fn without_this_part_nothing_of_it_is_left() {
    let older = |s: &mut State| s.db.crm = false;
    let off = |s: &mut State| s.db.off = vec![Part::Contacts];
    for (why, without) in [("older", older as fn(&mut State)), ("off", off)] {
        let mut s = State::mock();
        without(&mut s);
        let mut ui = Ui::new(s);
        assert!(!ui.has("nav-Customers"), "{why}");
        ui.keys("gc");
        assert_eq!(ui.s().screen, Screen::Inbox, "{why}");
        // A link or an old button still says what is the matter.
        ui.run(Act::Go(Screen::Customers));
        assert!(ui.s().toast.is_some(), "{why}");
        assert_eq!(ui.s().screen, Screen::Inbox, "{why}");
        ui.run(Act::Palette);
        ui.0.update(|s, _| {
            s.query = rune::TextEdit::new("new customer");
            s.palette_typed();
        });
        let all = ui.s().results();
        let made = |i: &PalItem| matches!(i.act, Act::Crm(_));
        assert!(!all.iter().flatten().any(made), "{why}");
    }
}

/// Somebody switches the part off while another one looks at a company.
#[test]
fn nobody_stays_in_a_part_that_is_gone() {
    let mut ui = Ui::new(State::mock());
    let on = company(ui.s());
    ui.run(Act::Crm(CrmAct::Open(on)));
    assert!(ui.panel());
    let mut db = ui.s().db.clone();
    db.off = vec![Part::Contacts];
    ui.0.update(|s, _| s.replace_db(db));
    ui.settle();
    assert_eq!(ui.s().screen, Screen::Inbox);
    assert!(!ui.panel());
    assert!(
        !ui.s().db.companies.is_empty(),
        "off hides, it deletes nothing"
    );
}

/// A company, a person in it and its deal are one customer: whichever of them somebody follows, the
/// same row opens.
#[test]
fn a_customer_opens_beside_the_list() {
    let mut ui = Ui::customers(false);
    let on = company(ui.s());
    let row = ui.s().db.row_of(&on).unwrap();
    ui.run(Act::Crm(CrmAct::Open(on.clone())));
    assert!(ui.panel() && ui.has("issues"));
    assert_eq!(ui.s().record().as_ref(), Some(&row));
    let name = ui.s().db.companies[0].name.clone();
    assert_eq!(ui.s().title_edit.text, name);
    ui.key(Key::Escape);
    assert!(!ui.panel() && ui.s().screen == Screen::Customers);
    // From elsewhere it opens over what is there, as an issue does.
    ui.run(Act::Go(Screen::Inbox));
    let person = ui.s().db.people_of(&on.id)[0].id.clone();
    let person = RecordId::new(CrmKind::Contact, person);
    ui.run(Act::Crm(CrmAct::Open(person)));
    assert!(ui.panel() && ui.s().screen == Screen::Inbox);
    assert_eq!(ui.s().record().as_ref(), Some(&row));
    // One that somebody removes takes its panel along, and comes back with undo.
    ui.run(Act::Crm(CrmAct::Archive(vec![row.id.clone()])));
    assert!(!ui.panel() && ui.s().db.customer_at(&row.id).is_none());
    ui.keys("z");
    let back = ui.s().db.customer_at(&row.id);
    assert_eq!(back.unwrap().name(), name);
}

/// Everybody is there once: each deal, then who has none.
#[test]
fn everybody_stands_in_one_place_by_what_is_next() {
    let ui = Ui::customers(false);
    let (s, all) = (ui.s(), ui.s().groups());
    let stages = s.db.pipelines[0].stages.iter().map(|x| stage(x.id));
    let keys: Vec<_> = all.iter().map(|g| g.0.clone()).collect();
    assert_eq!(keys, stages.chain([stage("")]).collect::<Vec<_>>());
    let last = all.len() - 1;
    let deals: usize = all[..last].iter().map(|g| g.1.len()).sum();
    assert_eq!(deals, s.db.deals.len());
    for id in ui.ids(last) {
        assert!(s.db.deals_of(&id).is_empty(), "{id}");
    }
    for n in 0..all.len() {
        let order = ui.ids(n).into_iter().map(|id| {
            let steps = s.db.customer_at(&id).unwrap().steps(&s.db);
            let day = steps.first().map(|i| i.due.as_ref().map(|d| d.day));
            day.map_or(i32::MAX, |day| day.unwrap_or(i32::MAX - 1))
        });
        let order: Vec<_> = order.collect();
        assert!(order.is_sorted(), "{order:?}");
    }
}

/// The tabs show the same list with fewer rows.
#[test]
fn the_tabs_say_who_is_mine_and_who_waits() {
    let mut ui = Ui::customers(false);
    let count = |ui: &Ui| ui.s().groups().iter().map(|g| g.1.len()).sum::<usize>();
    let every = count(&ui);
    ui.lists(Do::Tab(Tab::Mine));
    let mine = count(&ui);
    assert!(mine > 0 && mine < every);
    let me = ui.s().db.me.clone();
    for id in ui.s().order() {
        let c = ui.s().db.customer_at(&id).unwrap();
        assert_eq!(c.owner(&ui.s().db), me);
    }
    ui.lists(Do::Tab(Tab::Unplanned));
    let waits = ui.s().order();
    assert!(!waits.is_empty() && waits.contains(&ui.s().cur));
    for id in waits {
        let c = ui.s().db.customer_at(&id).unwrap();
        assert!(c.steps(&ui.s().db).is_empty());
        assert!(c.stage.is_none_or(|x| x.kind == StageKind::Open));
    }
}

/// What is over and who has no deal wait behind a press. Without any deal they are the list.
#[test]
fn closed_groups_open_with_a_press() {
    for board in [false, true] {
        let mut ui = Ui::customers(board);
        let won = stage(ui.stage(StageKind::Won));
        assert!(ui.s().folded(&won) && ui.s().folded(&stage("")));
        ui.run(Act::Fold(won.clone()));
        assert!(!ui.s().folded(&won), "board {board}");
    }
    let mut ui = Ui::customers(true);
    let won = stage(ui.stage(StageKind::Won)).key();
    assert!(!ui.has(&format!("cards-{won}")));
    ui.click(&format!("col-{won}"));
    assert!(ui.has(&format!("cards-{won}")));
    ui.0.update(|s, _| s.db.deals = vec![].into());
    ui.settle();
    assert!(!ui.s().folded(&stage("")));
}

/// Ten thousand rows: only what is seen is built, and nothing is sorted again before something is
/// another one.
#[test]
fn a_long_list_is_worked_out_once_for_each_change() {
    let mut s = State::mock();
    let one = s.db.deals[0].clone();
    s.db.deals.extend((0..10_000).map(|n| {
        let mut d = (*one).clone();
        d.id = uuid::Uuid::from_u128(n + 1).to_string();
        d.into()
    }));
    let mut ui = Ui::new(s);
    ui.run(Act::Go(Screen::Customers));
    let list = ui.s().crm_deck();
    ui.key(Key::Down);
    ui.run(Act::Fold(list.groups[0].0.clone()));
    assert!(std::sync::Arc::ptr_eq(&list, &ui.s().crm_deck()));
    assert!(ui.0.elements().len() < 3000);
    ui.0.update(|s, _| s.db.deals.retain(|d| d.id != one.id));
    assert!(!std::sync::Arc::ptr_eq(&list, &ui.s().crm_deck()));
}

#[test]
fn a_line_adds_somebody_with_a_company() {
    let mut ui = Ui::customers(false);
    let count = |ui: &Ui| (ui.s().db.contacts.len(), ui.s().db.companies.len());
    let before = count(&ui);
    ui.keys("n");
    assert!(ui.s().crm.lists.add.focused, "the caret is in the line");
    ui.keys("Lind GmbH, Vera Lind, vera@lind-moebel.example");
    ui.key(Key::Enter);
    assert_eq!(count(&ui), (before.0 + 1, before.1 + 1));
    // It stands in the first stage, and the cursor is on it.
    let new = ui.s().cur.clone();
    assert!(ui.ids(0).contains(&new) && ui.has(&format!("row-{new}")));
    assert_eq!(ui.s().db.customer_at(&new).unwrap().name(), "Lind GmbH");
    let c = ui.s().db.contacts.iter().find(|c| c.name == "Vera Lind");
    let c = c.unwrap().clone();
    assert_eq!(c.email, "vera@lind-moebel.example");
    let company = ui.s().db.company(&c.companies[0]).unwrap();
    assert_eq!(&*company.name, "Lind GmbH");
    // The same address again: nobody is made twice.
    ui.keys("Vera, vera@lind-moebel.example");
    assert!(ui.has("crm-already") && !ui.has("crm-anyway"));
    ui.key(Key::Enter);
    assert_eq!(ui.s().db.contacts.len(), before.0 + 1);
    assert_eq!(ui.s().record().map(|r| r.id), Some(new));
    // Away with all three of them, in one step.
    ui.key(Key::Escape);
    ui.keys("z");
    assert_eq!(count(&ui), before);
}

/// N on the board opens the line as the first card, and nowhere across the page.
#[test]
fn the_board_adds_on_its_first_column() {
    let mut ui = Ui::customers(true);
    assert!(!ui.has("crm-line"));
    ui.keys("n");
    let first = ui.0.elements();
    let rect = |key: &str| {
        first
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
            .rect
    };
    let column = rect(&format!("col-{}", ui.s().groups()[0].0.key()));
    let line = rect("crm-line");
    assert!(line[0] >= column[0] && line[0] + line[2] <= column[0] + column[2]);
    ui.keys("Lind GmbH");
    ui.key(Key::Enter);
    let new = ui.s().cur.clone();
    assert_eq!(ui.s().db.customer_at(&new).unwrap().name(), "Lind GmbH");
    ui.key(Key::Escape);
    assert!(!ui.has("crm-line"));
}

#[test]
fn a_card_goes_to_another_stage_by_hand_and_by_menu() {
    let mut ui = Ui::customers(true);
    let stages: Vec<_> = ui.s().db.pipelines[0].stages.iter().map(|x| x.id).collect();
    let id = ui.ids(0)[0].clone();
    let grip = ui.at(&format!("row-{id}"));
    let there = ui.at(&format!("row-{}", ui.ids(1)[0]));
    ui.drag(grip, there);
    assert_eq!(ui.deal(&id).stage, stages[1]);
    assert!(ui.s().lift.is_none());
    ui.keys("z");
    assert_eq!(ui.deal(&id).stage, stages[0]);
    // Two at once, with the menu of an issue's status.
    ui.run(Act::Close);
    let two = ui.ids(0)[..2].to_vec();
    ui.0.update(|s, _| s.sel = two.iter().cloned().collect());
    ui.keys("s");
    assert!(matches!(ui.s().ov, Some(Overlay::Menu(_))));
    ui.keys("3");
    assert!(two.iter().all(|id| ui.deal(id).stage == stages[2]));
    ui.keys("z");
    assert!(two.iter().all(|id| ui.deal(id).stage == stages[0]));
}

/// Whoever has no deal gets one with the first stage, and stays selected and open under it.
#[test]
fn a_company_without_a_deal_gets_one_with_its_stage() {
    let mut ui = Ui::customers(false);
    ui.run(Act::Fold(stage("")));
    let last = ui.s().groups().len() - 1;
    let id = ui.ids(last)[0].clone();
    let name = ui.s().db.customer_at(&id).unwrap().name().to_string();
    ui.run(Act::Open(id.clone()));
    let to = ui.s().db.pipelines[0].stages[1].id;
    ui.lists(Do::Set("stage", vec![id.clone()], serde_json::json!(to)));
    let now = ui.s().open.clone().unwrap();
    assert_ne!(now, id);
    assert_eq!(ui.deal(&now).stage, to);
    assert_eq!(ui.s().db.customer_at(&now).unwrap().name(), name);
    ui.run(Act::Undo { sure: false });
    assert_eq!(ui.s().open.as_ref(), Some(&id));
}

#[test]
fn an_empty_list_offers_to_bring_them() {
    let mut s = State::mock();
    s.db.deals = vec![].into();
    (s.db.companies, s.db.contacts) = (vec![].into(), vec![].into());
    let mut ui = Ui::new(s);
    ui.run(Act::Go(Screen::Customers));
    ui.click("crm-empty-bring");
    assert_eq!(ui.s().screen, Screen::CrmImport);
}

/// How somebody looks at them stays on this computer.
#[test]
fn the_board_is_there_the_next_time() {
    let file = std::env::temp_dir().join(format!("zack-crm-{}/theme", std::process::id()));
    let mut s = State::mock().with_prefs(file.clone());
    s.apply(Act::Go(Screen::Customers));
    s.apply(Act::Board(true));
    s.apply(Act::Fold(stage("")));
    let mut s = State::mock().with_prefs(file.clone());
    s.apply(Act::Go(Screen::Customers));
    assert!(s.is_board() && !s.folded(&stage("")));
    // The issues have a layout of their own.
    s.apply(Act::Go(Screen::Issues));
    assert!(!s.is_board());
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn cmd_k_finds_people_companies_and_deals() {
    let mut s = State::mock();
    let find = |s: &mut State, q: &str| -> Vec<PalItem> {
        s.query = rune::TextEdit::new(q);
        s.palette_typed();
        s.results().into_iter().flatten().collect()
    };
    s.apply(Act::Palette);
    assert!(matches!(s.ov, Some(Overlay::Palette { .. })));
    let company = s.db.companies[20].clone();
    let all = find(&mut s, &company.name.to_lowercase());
    let opens = |kind| {
        let is = move |i: &&PalItem| matches!(&i.act, Act::Crm(CrmAct::Open(r)) if r.kind == kind);
        all.iter().find(is).map(|i| i.text.clone())
    };
    assert_eq!(opens(CrmKind::Company), Some(company.name.clone()));
    assert!(opens(CrmKind::Deal).is_none_or(|d| d.starts_with(&company.name)));
    let person = s.db.contacts.iter().find(|c| c.project.is_empty());
    let person = person.unwrap().clone();
    let first = find(&mut s, &person.name).remove(0);
    s.apply(first.act);
    let on = RecordId::new(CrmKind::Contact, &*person.id);
    assert_eq!(s.record(), s.db.row_of(&on));
}

/// The sample is what somebody sees first, and the pictures are taken of it.
#[test]
fn the_sample_has_customers() {
    let s = State::mock();
    let db = &s.db;
    let sizes = (db.companies.len(), db.contacts.len(), db.deals.len());
    assert_eq!(sizes, (40, 120, 45));
    assert!(db.pipelines.len() == 1 && db.fields.len() >= 6 && db.notes.len() > 80);
    let currencies: std::collections::BTreeSet<_> = db.deals.iter().map(|d| &*d.currency).collect();
    assert_eq!(currencies.len(), 2);
    let tasks = db.issues.iter().filter(|i| i.task.is_some());
    assert!(tasks.clone().count() >= 10 && tasks.clone().all(|i| !i.about.is_empty()));
    // Nobody has the address of a real person, and nobody stands there twice.
    let mails = || db.contacts.iter().map(|c| &*c.email);
    assert!(mails().all(|m| m.ends_with("example.com")));
    let mut names: Vec<_> = db.contacts.iter().map(|c| &*c.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 120);
    // Every ID leads somewhere.
    for d in db.deals.iter() {
        assert!(db.deal_stage(d).is_some(), "{}", d.name);
        assert!(
            d.companies
                .iter()
                .flatten()
                .all(|id| db.company(&id.to_string()).is_some())
        );
        assert!(
            d.contacts
                .iter()
                .flatten()
                .all(|id| db.contact(&id.to_string()).is_some())
        );
        assert!(!db.notes_of(&d.id).is_empty(), "{}", d.name);
    }
    for r in db.notes.iter().flat_map(|n| &n.about) {
        assert!(db.record_name(r).is_some(), "{r:?}");
    }
    assert!(
        db.contacts.iter().any(|c| db.notes_of(&c.id).is_empty()),
        "one is new"
    );
}

/// A row that is made or changed in the sample says the same as one that came from a server.
#[test]
fn a_change_shows_at_once_and_goes_back_as_one_step() {
    let mut s = State::mock();
    let before = s.db.clone();
    let line = s.db.pipelines[0].clone();
    let won = line
        .stages
        .iter()
        .find(|x| x.kind == StageKind::Won)
        .unwrap();
    let open: Vec<_> = s.db.deals[..2]
        .iter()
        .map(|d| RecordId::new(CrmKind::Deal, &*d.id))
        .collect();
    let patch = serde_json::json!({"stage": won.id, "fields": {"terminals": 9}});
    s.save_records(
        "Won",
        open.iter().map(|r| (r.clone(), patch.clone())).collect(),
    );
    for r in &open {
        let d = s.db.deal(&r.id).unwrap();
        assert!(d.stage == won.id && d.closed.is_some() && d.close_on.is_some());
        assert_eq!(
            serde_json::json!(d.fields),
            serde_json::json!({"terminals": 9.0})
        );
    }
    s.apply(Act::Undo { sure: false });
    assert_eq!(s.db.deals, before.deals);
}
