//! The customers of a team: their one place in the sidebar, the list and the board by stage with a
//! pointer and a keyboard, and that all of it is gone where a team does not use it.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use zack_app::model::*;
use zack_app::state::contacts::ContactAct;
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
    // A stage folded to its edge takes a card and stays folded, as Done does with issues.
    let won = stage(stages[3]);
    assert!(ui.s().folded(&won) && ui.s().folded(&stage("")));
    let edge = ui.at(&format!("col-{}", won.key()));
    ui.drag(ui.at(&format!("row-{id}")), edge);
    assert_eq!(ui.deal(&id).stage, stages[3]);
    assert!(ui.s().folded(&won));
    ui.keys("z");
    // Nobody loses a deal by a drop.
    let none = ui.at(&format!("col-{}", stage("").key()));
    ui.drag(ui.at(&format!("row-{id}")), none);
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

/// A company has one deal in one project, and its people can work on another one.
#[test]
fn a_project_shows_whose_deal_or_person_it_has() {
    let mut ui = Ui::customers(false);
    let here = |s: &State, id: &str| {
        let deck = s.crm_deck();
        let mut rows = deck.groups.iter().flat_map(|g| &g.1);
        rows.any(|n| deck.id(&s.db, *n) == Some(id))
    };
    let s = ui.s();
    let other = |c: &Customer| {
        let at = c.project(&s.db);
        !at.is_empty() && at != "import" && c.people.iter().all(|p| p.project != "import")
    };
    let mut all = s.db.deals.iter().filter_map(|d| s.db.customer_at(&d.id));
    let one = all.find(|c| !c.people.is_empty() && other(c)).unwrap();
    let (deal, person) = (one.main().id.to_string(), one.people[0].id.clone());
    let open = |ui: &mut Ui| {
        ui.run(Act::OpenProject("import".into()));
        ui.run(Act::Contact(ContactAct::Tab(true)));
        assert_eq!(ui.s().crm_project(), Some("import"));
    };
    open(&mut ui);
    assert!(!here(ui.s(), &deal));
    ui.0.update(|s, _| {
        let mut all = s.db.contacts.iter_mut();
        let one = all.find(|c| c.id == person).unwrap();
        std::sync::Arc::make_mut(one).project = "import".into();
    });
    ui.settle();
    assert!(here(ui.s(), &deal));
}

/// The row counts from the newest entry that the history beside it shows, whatever that is about.
#[test]
fn the_row_counts_from_the_newest_entry_of_the_history() {
    let agree = |s: &State| {
        let deck = s.crm_deck();
        let rows = deck.groups.iter().flat_map(|g| &g.1);
        for c in rows.filter_map(|n| s.db.customer_at(deck.id(&s.db, *n)?)) {
            let shown = s.timeline(&c).into_iter().map(|n| n.at);
            let shown = shown.filter(|at| *at <= s.now()).max();
            assert_eq!(c.last(&s.db, s.now()), shown, "{}", c.name());
        }
    };
    let mut ui = Ui::customers(false);
    agree(ui.s());
    // A company with an open deal and a closed one, and somebody who works there.
    let s = ui.s();
    let mut open = s.db.deals.iter().filter_map(|d| s.db.customer_at(&d.id));
    let (row, closed, person) = open
        .find_map(|c| {
            let (deal, firm) = (c.deal?, c.firm?);
            let mut others = s.db.deals_of(&firm.id).into_iter();
            let other = others.find(|d| d.id != deal.id && d.closed.is_some())?;
            let person = c.people.last()?.id.clone();
            deal.closed
                .is_none()
                .then(|| (deal.id.clone(), other.id.clone(), person))
        })
        .unwrap();
    let hours = |n| s.now() - chrono::TimeDelta::hours(n);
    let about = [
        (
            RecordId::new(CrmKind::Deal, &*closed),
            NoteKind::Call,
            hours(9),
        ),
        (
            RecordId::new(CrmKind::Contact, &*person),
            NoteKind::Email,
            hours(6),
        ),
        (
            RecordId::new(CrmKind::Deal, &*row),
            NoteKind::Note,
            hours(3),
        ),
    ];
    for (n, (r, kind, at)) in about.into_iter().enumerate() {
        let note = Note {
            kind,
            about: vec![r],
            ..Note::blank(&format!("said-{n}"), at)
        };
        ui.0.update(|s, _| s.db.notes.push(note.into()));
        agree(ui.s());
        let c = ui.s().db.customer_at(&row).unwrap();
        assert_eq!(c.last(&ui.s().db, ui.s().now()), Some(at));
    }
    // What is planned has not happened yet.
    let soon = ui.s().now() + chrono::TimeDelta::hours(5);
    let r = RecordId::new(CrmKind::Deal, &*row);
    let note = Note {
        kind: NoteKind::Meeting,
        about: vec![r],
        ..Note::blank("planned", soon)
    };
    ui.0.update(|s, _| s.db.notes.push(note.into()));
    agree(ui.s());
    ui.settle();
    // Under the pointer it says what it is, and the whole day.
    let all = ui.0.elements();
    let mut says = all.iter().filter_map(|e| e.help.as_deref());
    assert!(says.any(|x| x.starts_with("Last contact: Dec ") && x.ends_with(", 2026")));
}

/// What names a firm stays with it when its people go. What names none goes with them, as on the
/// server.
#[test]
fn what_names_a_firm_is_shown_with_that_firm() {
    let mut ui = Ui::customers(false);
    let s = ui.s();
    // Two firms with people, and one more deal of the first, with nobody named.
    let mut firms =
        s.db.companies
            .iter()
            .filter(|c| !s.db.people_of(&c.id).is_empty());
    let (old, new) = (firms.next().unwrap(), firms.next().unwrap());
    let (old, new) = (old.id.clone(), new.id.clone());
    let person = s.db.people_of(&old)[0].id.clone();
    let mut deal = (*s.db.deals[0]).clone();
    deal.id = zack_proto::Id::new_v4().to_string();
    deal.is.id = deal.id.parse().unwrap();
    deal.is.contacts = Some(vec![]);
    deal.is.companies = Some(vec![old.parse().unwrap()]);
    let deal_id = deal.id.clone();
    let hours = |n| s.now() - chrono::TimeDelta::hours(n);
    let (first, second, third) = (hours(3), hours(2), hours(4));
    let on = |kind, id: &str| RecordId::new(kind, id);
    let her = on(CrmKind::Contact, &person);
    let all = [
        (
            "with-firm",
            first,
            vec![her.clone(), on(CrmKind::Company, &old)],
        ),
        (
            "with-deal",
            second,
            vec![her.clone(), on(CrmKind::Deal, &deal_id)],
        ),
        ("alone", third, vec![her.clone()]),
    ];
    let task = s.db.issues.iter().find(|i| i.task.is_some()).unwrap();
    let task = (**task).clone();
    ui.0.update(|s, _| {
        s.db.deals.push(deal.into());
        s.db.notes.retain(|n| !n.about.contains(&her));
        s.db.issues.retain(|i| !i.about.contains(&her));
        for (id, at, about) in all {
            let note = Note {
                kind: NoteKind::Call,
                about: about.clone(),
                ..Note::blank(id, at)
            };
            s.db.notes.push(note.into());
            let mut issue = task.clone();
            (issue.id, issue.about, issue.stored) = (id.into(), about, Stored::Todo);
            s.db.issues.push(issue.into());
        }
        let mut people = s.db.contacts.iter_mut();
        let her = people.find(|c| c.id == person).unwrap();
        let her = std::sync::Arc::make_mut(her);
        // The newest of her own notes, as the server says it.
        (her.companies, her.last) = (vec![new.clone()], Some(second));
    });
    let s = ui.s();
    let mine = |id: &str| {
        let c = s.db.customer_at(id).unwrap();
        let ours = |id: &str| ["with-firm", "with-deal", "alone"].contains(&id);
        let notes: Vec<_> = c.notes(&s.db).iter().map(|n| n.id.clone()).collect();
        let steps: Vec<_> = c.steps(&s.db).iter().map(|i| i.id.clone()).collect();
        let mut both = [notes, steps];
        for all in &mut both {
            all.retain(|id| ours(id));
            all.sort();
        }
        both
    };
    assert_eq!(mine(&new), [["alone"], ["alone"]]);
    let c = s.db.customer_at(&new).unwrap();
    let shown = s.timeline(&c).into_iter().map(|n| n.at);
    let shown = shown.filter(|at| *at <= s.now()).max();
    assert_eq!(c.last(&s.db, s.now()), shown);
    assert_ne!(shown, Some(second));
    // The firm keeps what was about it, and its deal has an issue of its own.
    let [notes, steps] = mine(&old);
    assert_eq!(notes, ["with-deal", "with-firm"]);
    assert_eq!(steps, ["with-firm"]);
    assert_eq!(mine(&deal_id), [["with-deal", "with-firm"]; 2]);
    // The person alone has all of it.
    assert_eq!(s.db.notes_of(&person).len(), 3);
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

// ── What narrows the list, and what a team changes in it ───────────────────

impl Ui {
    /// Chooses the entry with these words in the open menu.
    fn pick(&mut self, words: &str) {
        let Some(Overlay::Menu(menu)) = &self.s().ov else {
            panic!("no menu for {words}")
        };
        let n = menu.items.iter().position(|i| i.text == words);
        self.run(Act::MenuRun(
            n.unwrap_or_else(|| panic!("no {words} in {:?}", menu.title)),
        ));
    }
    /// How many rows the list has.
    fn rows(&self) -> usize {
        self.s().groups().iter().map(|g| g.1.len()).sum()
    }
    fn names(&self) -> Vec<String> {
        let all = self.s().db.pipelines[0].stages.iter();
        all.map(|x| x.name.to_string()).collect()
    }
}

#[test]
fn a_filter_narrows_the_list_and_every_part_goes_away_alone() {
    let mut ui = Ui::customers(false);
    let all = ui.rows();
    // The same button and the same menu as for issues, down to the values.
    ui.click("filter");
    ui.pick("Stage");
    ui.pick("Offer");
    let offers = ui.rows();
    assert!(offers > 0 && offers < all);
    assert!(ui.has("chips"));
    ui.click("filter");
    ui.pick("Next step");
    ui.pick("No next step");
    assert!(ui.rows() < offers);
    let parts = ui.s().filter_parts();
    let named: Vec<_> = parts.iter().map(|p| &*p.name).collect();
    assert_eq!(named, ["Stage: Offer", "No next step"]);
    ui.run(Act::SetFilter(parts[1].rest.clone().into()));
    assert_eq!(ui.rows(), offers);
    ui.run(Act::ClearFilter);
    assert_eq!((ui.rows(), ui.has("chips")), (all, false));
    // The filter of the issues is another one.
    ui.run(Act::FilterBy(0));
    ui.pick("Offer");
    ui.run(Act::Go(Screen::Issues));
    assert!(ui.s().filter_parts().is_empty());
}

#[test]
fn an_own_field_is_a_part_of_the_filter() {
    let mut ui = Ui::customers(false);
    let own = ui.s().db.own_fields(CrmKind::Deal).next();
    let own = own.or(ui.s().db.own_fields(CrmKind::Company).next());
    let name = own.unwrap().name.to_string();
    let all = ui.rows();
    ui.click("filter");
    ui.pick(&name);
    let Some(Overlay::Menu(menu)) = &ui.s().ov else {
        panic!("no values")
    };
    let first = menu.items[0].text.clone();
    ui.pick(&first);
    assert!(ui.rows() > 0 && ui.rows() < all, "{name}: {first}");
}

#[test]
fn a_view_of_customers_is_saved_with_its_tab_and_its_look() {
    use zack_app::state::lists::Do as Views;
    let mut ui = Ui::customers(false);
    ui.lists(Do::Tab(Tab::Mine));
    ui.run(Act::FilterBy(0));
    ui.pick("Offer");
    let mine = ui.rows();
    ui.run(Act::Board(true));
    ui.click("save-view");
    ui.0.update(|s, _| s.lists.form.name = rune::TextEdit::new("My offers"));
    ui.key(Key::Enter);
    let v = ui.s().saved().unwrap().clone();
    let list = v.filter.list.as_ref().unwrap();
    assert!(list.owners.is_some(), "the tab is a part of it: {list:?}");
    assert_eq!((v.name.as_str(), ui.rows()), ("My offers", mine));

    // Another tab, and back to it as it was.
    ui.run(Act::Board(false));
    ui.lists(Do::Tab(Tab::All));
    assert!(ui.rows() > mine && ui.s().saved().is_none());
    ui.run(Act::View(v.id.clone()));
    assert!(ui.s().is_board() && ui.s().on_customers());
    assert_eq!(ui.rows(), mine);
    // A change stays here until somebody saves it.
    let parts = ui.s().filter_parts();
    ui.run(Act::SetFilter(parts[0].rest.clone().into()));
    assert!(ui.s().strayed() && ui.has("update-view"));
    ui.run(Views::Reset(v.id.clone()).into());
    assert!(!ui.s().strayed() && ui.rows() == mine);
    ui.run(Views::Drop(v.id.clone()).into());
    assert!(ui.s().saved().is_none() && ui.s().on_customers());
    ui.run(Act::Undo { sure: false });
    assert!(ui.s().db.views.iter().any(|x| x.id == v.id));
}

#[test]
fn a_stage_changes_where_it_stands() {
    let mut ui = Ui::customers(false);
    let first = ui.s().db.pipelines[0].stages[0].clone();
    // Another name, typed in the head of the group.
    assert!(ui.has(&format!("stage-more-{}", first.id)));
    let rows = ui.s().stage_rows(&first.id.to_string());
    assert_eq!((rows.len(), &*rows[0].text), (4, "Rename"));
    ui.run(rows[0].act.clone());
    assert!(ui.has("crm-stage"));
    ui.0.update(|s, _| {
        let edit = s.crm.lists.naming.as_mut().unwrap();
        edit.1 = rune::TextEdit::new("New ones");
    });
    ui.key(Key::Enter);
    assert_eq!(ui.names()[0], "New ones");
    ui.run(Act::Undo { sure: false });
    assert_eq!(ui.names()[0], "Lead");
    // Escape leaves everything as it was.
    ui.lists(Do::Name(first.id));
    ui.key(Key::Escape);
    assert!(!ui.has("crm-stage") && ui.names()[0] == "Lead");

    ui.lists(Do::Stage(first.id, 1));
    assert!(ui.has("crm-stage"), "its name can be typed at once");
    ui.0.update(|s, _| {
        let edit = s.crm.lists.naming.as_mut().unwrap();
        edit.1 = rune::TextEdit::new("Demo");
    });
    ui.key(Key::Enter);
    assert_eq!(ui.names()[..3], ["Lead", "Demo", "Talking"]);
    let demo = ui.s().db.pipelines[0].stages[1].id;
    let head = format!("group-{}", stage(demo).key());
    assert!(ui.has(&head), "it stands there before anybody is in it");
    ui.lists(Do::Tab(Tab::Mine));
    assert!(!ui.has(&head));
    // Nobody is in it, so nothing is asked.
    ui.lists(Do::Drop(demo, None));
    assert_eq!(ui.names().len(), 5);
}

#[test]
fn a_stage_that_goes_asks_where_its_customers_go() {
    for board in [false, true] {
        let mut ui = Ui::customers(board);
        let before = ui.s().db.clone();
        let stages = before.pipelines[0].stages.clone();
        let (offer, talking) = (stages[2].id, stages[1].id);
        let there: Vec<_> = before.deals.iter().filter(|d| d.stage == offer).collect();
        assert!(!there.is_empty());
        ui.lists(Do::Drop(offer, None));
        assert_eq!(ui.names().len(), 5, "first it asks");
        ui.pick("Talking");
        assert_eq!(ui.names().len(), 4);
        assert!(there.iter().all(|d| ui.deal(&d.id).stage == talking));
        ui.run(Act::Undo { sure: false });
        assert_eq!(ui.s().db.pipelines, before.pipelines);
        assert_eq!(ui.s().db.deals, before.deals);
        // There is always one that is won and one that is lost.
        let won = ui.stage(StageKind::Won).to_string();
        let rows = ui.s().stage_rows(&won);
        assert_eq!(rows.len(), 1, "it can only be called otherwise");
    }
}

#[test]
fn only_who_may_sees_what_changes_a_stage() {
    let mut s = State::mock();
    let me = s.db.me.clone();
    s.db.who.iter_mut().find(|w| w.id == me).unwrap().admin = false;
    let first = s.db.pipelines[0].stages[0].id;
    let mut ui = Ui::new(s);
    ui.run(Act::Go(Screen::Customers));
    assert!(!ui.has(&format!("stage-more-{first}")));
}

#[test]
fn a_second_pipeline_stands_beside_the_title() {
    let mut ui = Ui::customers(false);
    assert!(!ui.has("crm-pipeline"), "one needs no choice");
    ui.0.update(|s, _| {
        let mut more = Rec::clone(&s.db.pipelines[0]);
        more.id = Id::from_u128(77).to_string();
        more.is.id = Id::from_u128(77);
        more.is.name = "Service".into();
        for (n, x) in more.is.stages.iter_mut().enumerate() {
            x.id = Id::from_u128(80 + n as u128);
        }
        s.db.pipelines.push(more);
    });
    ui.settle();
    let first = ui.ids(0)[0].clone();
    ui.click("crm-pipeline");
    ui.pick("Service");
    assert!(ui.rows() < 40, "only who has no deal stands in it");
    // Whoever is looked for is seen, whatever the list shows.
    ui.run(Act::Crm(CrmAct::Open(RecordId::new(
        CrmKind::Deal,
        &*first,
    ))));
    assert_eq!(ui.s().cur, first);
    assert!(ui.has(&format!("row-{first}")));
}

#[test]
fn opening_from_elsewhere_brings_the_row_into_view() {
    let mut ui = Ui::customers(false);
    let won = ui.ids(3)[0].clone();
    ui.lists(Do::Tab(Tab::Unplanned));
    assert!(!ui.has(&format!("row-{won}")));
    // From an issue, from the search or from a link: it is the same way.
    ui.run(Act::Go(Screen::Issues));
    ui.run(Act::Go(Screen::Customers));
    ui.run(Act::Crm(CrmAct::Open(RecordId::new(CrmKind::Deal, &*won))));
    assert_eq!((&ui.s().cur, ui.s().crm_tab()), (&won, Tab::All));
    assert!(ui.has(&format!("row-{won}")) && ui.panel());
    // Also with the pointer, from the search, while somebody else is open beside the list.
    let far = ui.ids(2).pop().unwrap();
    for id in [&far, &ui.ids(0)[0].clone()] {
        ui.0.update(|s, _| s.pointer = true);
        ui.run(Act::Crm(CrmAct::Open(RecordId::new(CrmKind::Deal, &**id))));
        let (_, y) = ui.at(&format!("row-{id}"));
        assert!(y > 90.0 && y < 900.0, "{y}");
    }
}

#[test]
fn who_is_archived_comes_back_whole() {
    let mut ui = Ui::customers(false);
    let before = ui.s().db.clone();
    // The only deal of its firm: all of the customer goes.
    let only = |id: &&String| {
        let c = before.customer_at(id).unwrap();
        c.firm.is_some_and(|f| before.deals_of(&f.id).len() == 1)
    };
    let id = ui.ids(0).iter().find(only).unwrap().clone();
    let name = before.customer_at(&id).unwrap().name().to_owned();
    ui.run(Act::Crm(CrmAct::Archive(vec![id.clone()])));
    assert!(ui.s().db.customer_at(&id).is_none());
    ui.click("crm-more");
    ui.pick("Archive");
    let away = ui.s().customers_away();
    assert_eq!(away.len(), 1);
    assert_eq!(away[0].1, name);
    ui.click(&format!("back-{}", away[0].0.id));
    ui.lists(Do::Tab(Tab::All));
    let (now, old) = (ui.s().db.customer_at(&id), before.customer_at(&id));
    let (now, old) = (now.unwrap(), old.unwrap());
    assert_eq!(
        (now.name(), now.people.len()),
        (old.name(), old.people.len())
    );
    assert!(ui.s().customers_away().is_empty());
}

#[test]
fn the_address_for_mails_is_one_click_away_and_only_where_there_is_one() {
    let mut ui = Ui::customers(false);
    let clip = rune::clipboard::memory();
    ui.0.use_clipboard(&clip);
    let there = |ui: &Ui| {
        let all = ui.0.elements();
        all.iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Send mails along"))
    };
    let mail = ui.s().db.crm_settings[0].mail.clone();
    ui.click("crm-more");
    assert!(there(&ui));
    ui.pick("Send mails along");
    assert_eq!(clip.text().as_deref(), mail.as_ref());
    assert_eq!(ui.s().toast.as_ref().unwrap().text, "Copied");
    // Nothing opens for it.
    assert!(ui.s().ov.is_none() && ui.s().screen == Screen::Customers);

    ui.0.update(|s, _| s.db.crm_settings[0].is.mail = None);
    ui.click("crm-more");
    assert!(ui.s().ov.is_some() && !there(&ui));
}

/// Its next step is an issue, how far it is stands on its deal. Neither is a field of a person.
#[test]
fn a_person_and_a_deal_offer_no_field_of_version_1_0() {
    let ui = Ui::customers(false);
    let db = &ui.s().db;
    let person = RecordId::new(CrmKind::Contact, &*db.contacts[0].id);
    let deal = RecordId::new(CrmKind::Deal, &*db.deals[0].id);
    for r in [person, deal] {
        for filled in [true, false] {
            let all = ui.s().facts(&r, &[], filled);
            let names: Vec<_> = all.iter().map(|f| f.name().into_owned()).collect();
            let old = |n: &String| ["stage", "next"].contains(&&**n);
            assert!(!names.iter().any(old), "{names:?}");
        }
    }
}

#[test]
fn a_new_field_can_be_filled_in_at_once() {
    use zack_app::state::crm_record::{Adding, Do as Record};
    let mut ui = Ui::customers(false);
    let id = ui.ids(0)[0].clone();
    ui.run(Act::Open(id));
    let add = |ui: &mut Ui, line: &str| {
        ui.run(Record::New(Adding::Fact).into());
        ui.0.update(|s, _| s.crm.record.line = rune::TextEdit::new(line));
        ui.run(Record::Added.into());
    };
    let fields = ui.s().db.fields.len();
    add(&mut ui, "Till system");
    ui.pick("Text");
    assert_eq!(ui.s().db.fields.len(), fields + 1);
    assert!(ui.has("record-field"), "it asks for the first value");
    // What there is to choose stands behind the name.
    add(&mut ui, "Mood: good, bad");
    let made = ui
        .s()
        .db
        .fields
        .iter()
        .find(|f| &*f.name == "Mood")
        .unwrap();
    let names: Vec<_> = made
        .options
        .iter()
        .flatten()
        .map(|o| o.name.to_string())
        .collect();
    assert_eq!(names, ["good", "bad"]);
    add(&mut ui, "Mood");
    ui.pick("Number");
    assert_eq!(ui.s().db.fields.len(), fields + 2, "the name is taken");
}
