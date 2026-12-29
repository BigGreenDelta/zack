//! The lists of contacts, companies and deals, and the board of deals, with a pointer and a keyboard.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use std::sync::Arc;
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
use zack_app::state::crm_lists::{Do, For, Sheet, entry};
use zack_app::state::crm_rules::{Do as Filter, now, strayed};
use zack_app::state::{Act, Overlay, Screen, State};
use zack_app::theme::{Accent, Theme};
use zack_app::{keys, views};
use zack_proto::CrmLayout;

const DT: f64 = 1.0 / 60.0;

struct Ui {
    rt: Runtime<State>,
}
impl Ui {
    fn of(s: State, screen: Screen, size: (f32, f32)) -> Self {
        let mut rt = Runtime::new(s, views::view, size, Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        let mut ui = Self { rt };
        ui.settle();
        ui.run(Act::Go(screen));
        ui
    }
    fn new(screen: Screen) -> Self {
        Self::of(State::mock(), screen, (1440.0, 900.0))
    }
    fn table(screen: Screen) -> Self {
        let mut ui = Self::new(screen);
        ui.lists(Do::Layout(CrmLayout::List));
        ui
    }
    fn settle(&mut self) {
        // What gets the caret once it is shown gets it a frame later.
        for n in 0..240 {
            if !self.rt.frame(DT) && n > 2 {
                break;
            }
        }
    }
    /// So long that the next press is not the second one of a double click.
    fn wait(&mut self) {
        for _ in 0..40 {
            self.rt.frame(DT);
        }
    }
    fn s(&self) -> &State {
        &self.rt.state
    }
    fn run(&mut self, act: Act) {
        self.rt.update(|s, tx| s.run(act, tx));
        self.settle();
    }
    fn lists(&mut self, act: Do) {
        self.run(Act::Crm(CrmAct::Lists(act)));
    }
    fn with(&mut self, key: Key, mods: Mods) {
        self.rt.key(KeyEvent { key, mods });
        self.settle();
    }
    fn key(&mut self, key: Key) {
        self.with(key, Mods::default());
    }
    fn keys(&mut self, text: &str) {
        let all = text.chars();
        all.for_each(|c| self.key(Key::Text(c.into())));
    }
    fn has(&self, key: &str) -> bool {
        self.rt.find(key).is_some()
    }
    fn at(&self, key: &str) -> (f32, f32) {
        let at = self.rt.find(key);
        at.unwrap_or_else(|| panic!("{key} is not on screen"))
    }
    fn click(&mut self, key: &str) {
        let (x, y) = self.at(key);
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.settle();
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.rt.pointer_move(from.0, from.1);
        self.rt.pointer_down(from.0, from.1);
        for n in 1..=8 {
            let part = n as f32 / 8.0;
            let at = |a: f32, b: f32| a + (b - a) * part;
            self.rt.pointer_move(at(from.0, to.0), at(from.1, to.1));
            self.rt.frame(DT);
        }
        self.rt.pointer_up(to.0, to.1);
        self.settle();
    }
    /// The IDs of the list as they stand.
    fn ids(&self) -> Vec<String> {
        let list = self.s().crm_list();
        let all = list.rows.iter();
        all.map(|n| list.id(&self.s().db, *n).to_owned()).collect()
    }
    fn stage(&self, kind: StageKind) -> DealStage {
        let all = &self.s().db.pipelines[0].stages;
        all.iter().find(|x| x.kind == kind).unwrap().clone()
    }
    fn deal(&self, id: &str) -> &Rec<Deal> {
        self.s().db.deal(id).unwrap()
    }
    /// What stands in a column of the board, from above.
    fn cards(&self, stage: &str) -> Vec<String> {
        let list = self.s().crm_list();
        let column = list.columns.iter().find(|c| c.key == stage).unwrap();
        let all = column.rows.iter();
        all.map(|n| list.id(&self.s().db, *n).to_owned()).collect()
    }
}
fn shift() -> Mods {
    Mods {
        shift: true,
        ..Mods::default()
    }
}
fn alt() -> Mods {
    Mods {
        alt: true,
        ..Mods::default()
    }
}

#[test]
fn every_list_opens_with_the_views_that_everybody_has() {
    for (screen, tabs) in [
        (Screen::Contacts, 4),
        (Screen::Companies, 3),
        (Screen::Deals, 6),
    ] {
        let ui = Ui::new(screen);
        let usual = ui.s().crm_tabs().into_iter().filter(|t| t.0.len() < 10);
        assert_eq!(usual.count(), tabs, "{screen:?}");
        assert!(
            ui.has("crm-new") && ui.has("crm-find") && ui.has("crm-line"),
            "{screen:?}"
        );
        assert_eq!(ui.has("crm-board"), screen == Screen::Deals, "{screen:?}");
    }
}

#[test]
fn a_tab_shows_what_it_says() {
    let mut ui = Ui::new(Screen::Contacts);
    let me = ui.s().me_id();
    let all = ui.ids().len();
    ui.lists(Do::Tab("mine".into()));
    let mine = ui.ids();
    assert!(!mine.is_empty() && mine.len() < all);
    let list = ui.s().crm_list();
    let owner = |n: &usize| match list.record(&ui.s().db, *n) {
        Some(zack_proto::rules::Record::Contact(c)) => c.owner,
        _ => None,
    };
    assert!(list.rows.iter().all(|n| owner(n) == me));
    ui.lists(Do::Tab("nobody".into()));
    let list = ui.s().crm_list();
    let owner = |n: &usize| match list.record(&ui.s().db, *n) {
        Some(zack_proto::rules::Record::Contact(c)) => c.owner,
        _ => None,
    };
    assert!(list.rows.iter().all(|n| owner(n).is_none()));
}

/// Neither a task with a day nor a step that is still ahead. The mark on a card says the same as the
/// tab.
#[test]
fn nobody_forgets_what_has_no_next_step() {
    for (screen, of) in [
        (Screen::Contacts, CrmKind::Contact),
        (Screen::Deals, CrmKind::Deal),
    ] {
        let mut ui = Ui::new(screen);
        let all = ui.ids();
        ui.lists(Do::Tab("unplanned".into()));
        let found = ui.ids();
        assert!(!found.is_empty() && found.len() < all.len(), "{of:?}");
        let s = ui.s();
        let list = s.crm_list();
        for id in all {
            let n = match of {
                CrmKind::Deal => s.db.deals.iter().position(|d| d.id == id),
                _ => s.db.contacts.iter().position(|c| c.id == id),
            };
            let record = list.record(&s.db, n.unwrap()).unwrap();
            let marked = entry::unplanned(&s.db, &id, record, s.today());
            assert_eq!(found.contains(&id), marked, "{of:?} {id}");
        }
    }
}

/// An own field with choices stands on the cards as soon as the view has it, and a press filters.
#[test]
fn a_chip_on_a_card_is_a_filter() {
    let mut ui = Ui::new(Screen::Companies);
    ui.lists(Do::Layout(CrmLayout::Board));
    let chips = |ui: &Ui| {
        let all = ui.rt.elements();
        let chip = |k: &str| k.starts_with("crm-chip-");
        all.iter()
            .filter(|e| e.key.as_deref().is_some_and(chip))
            .count()
    };
    assert_eq!(chips(&ui), 0);
    ui.click("crm-columns");
    ui.run(Act::CloseOverlay);
    ui.lists(Do::Column("fields.till".into()));
    assert!(chips(&ui) > 0);
    let before = ui.ids().len();
    ui.click("crm-chip-tablet");
    let some = ui.ids().len();
    assert!(some > 0 && some < before);
    assert!(strayed(ui.s(), CrmKind::Company) && ui.has("rules-bar"));
    ui.click("crm-chip-tablet");
    assert_eq!(ui.ids().len(), before);
    assert!(now(ui.s(), CrmKind::Company).is_none());
}

/// Ten thousand rows: only what is seen is built, and nothing is filtered or sorted again before
/// something is another one.
#[test]
fn a_long_list_is_worked_out_once_for_each_change() {
    let mut s = State::mock();
    let mut all: Vec<Arc<Contact>> = vec![];
    for n in 0..10_000u32 {
        let mut c = (*s.db.contacts[n as usize % 100]).clone();
        c.id = format!("00000000-0000-4000-8000-{n:012}");
        c.name = format!("Person {n:05}");
        all.push(Arc::new(c));
    }
    s.db.contacts = all.into();
    let mut ui = Ui::of(s, Screen::Contacts, (1440.0, 900.0));
    let worked = |ui: &Ui| ui.s().crm.lists.worked.get();
    assert_eq!(ui.ids().len(), 10_000);
    let before = worked(&ui);
    ui.wait();
    (0..20).for_each(|_| ui.key(Key::Down));
    assert_eq!(worked(&ui), before, "moving around changes nothing");
    let elements = ui.rt.elements();
    let row = |k: &str| {
        k.strip_prefix("crm-")
            .is_some_and(|k| k.starts_with("0000"))
    };
    let built = elements
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(row))
        .count();
    assert!((10..80).contains(&built), "{built} rows are built");
    ui.lists(Do::Sort("name".into()));
    ui.lists(Do::Sort("name".into()));
    assert_eq!(worked(&ui), before + 2);
    assert_eq!(
        ui.s().db.contact(&ui.ids()[0]).unwrap().name,
        "Person 09999"
    );
}

#[test]
fn the_name_stays_while_the_other_columns_move() {
    let mut ui = Ui::of(State::mock(), Screen::Contacts, (900.0, 700.0));
    let id = ui.ids()[0].clone();
    let rect = |ui: &Ui, key: &str| {
        let all = ui.rt.elements();
        let e = all.iter().find(|e| e.key.as_deref() == Some(key));
        e.unwrap_or_else(|| panic!("no {key}")).rect
    };
    let columns = ui.s().crm_columns();
    let (name, other) = (
        format!("cell-{id}-name"),
        format!("cell-{id}-{}", columns[1]),
    );
    let before = [&name, &other].map(|k| rect(&ui, k)[0]);
    let (x, y) = ui.at(&name);
    ui.rt.wheel_xy(x, y, -120.0, 0.0);
    ui.settle();
    let after = [&name, &other].map(|k| rect(&ui, k)[0]);
    assert_eq!(before[0], after[0], "the name stays");
    assert!(after[1] < before[1] - 60.0, "{before:?} {after:?}");
    // The cell somebody types in is never outside, and never below the name.
    ui.rt.wheel_xy(x, y, 900.0, 0.0);
    ui.settle();
    let ways = [(false, columns.len()), (true, columns.len() + 2)];
    ui.lists(Do::Edit(id.clone(), columns[1].clone()));
    for (back, times) in ways {
        for _ in 0..times {
            let Some(cell) = &ui.s().crm.lists.cell else {
                break;
            };
            let [left, _, wide, _] = rect(&ui, &format!("cell-{id}-{}", cell.entry.field));
            let [start, _, first, _] = rect(&ui, &name);
            let field = cell.entry.field.clone();
            assert!(left + wide <= 901.0, "{field} at {left}");
            assert!(
                field == "name" || left >= start + first - 1.0,
                "{field} at {left}"
            );
            let mods = Mods {
                shift: back,
                ..Mods::default()
            };
            ui.with(Key::Tab, mods);
        }
        let last = columns.iter().rev().find(|c| *c != "last").cloned();
        if !back {
            ui.lists(Do::Edit(id.clone(), last.unwrap()));
        }
    }
}

#[test]
fn a_press_opens_it_beside_the_list_and_the_next_one_its_page() {
    let mut ui = Ui::new(Screen::Contacts);
    let id = ui.ids()[2].clone();
    let row = format!("cell-{id}-name");
    ui.click(&row);
    assert_eq!(ui.s().peeked().map(|r| &*r.id), Some(&*id));
    assert_eq!(ui.s().screen, Screen::Contacts);
    ui.wait();
    ui.click(&row);
    assert_eq!(ui.s().screen, Screen::Record);
}

#[test]
fn a_value_is_changed_where_it_stands() {
    let mut ui = Ui::table(Screen::Deals);
    let id = ui.ids()[0].clone();
    ui.click(&format!("cell-{id}-cents"));
    ui.click(&format!("cell-{id}-cents"));
    let cell = |ui: &Ui| {
        ui.s()
            .crm
            .lists
            .cell
            .as_ref()
            .map(|c| c.entry.field.clone())
    };
    assert_eq!(cell(&ui).as_deref(), Some("cents"));
    assert!(
        ui.s().peeked().is_none(),
        "what the first press opened is gone"
    );
    // All of it is selected, so typing takes its place.
    ui.keys("12,500");
    ui.key(Key::Tab);
    assert_eq!(ui.deal(&id).cents, Some(1_250_000));
    let columns = ui.s().crm_columns();
    let at = columns.iter().position(|c| c == "cents").unwrap();
    let next = cell(&ui).expect("Tab goes on");
    assert!(columns.iter().position(|c| *c == next).unwrap() > at);
    ui.key(Key::Escape);
    assert_eq!(cell(&ui), None);
    let all = ui.rt.elements();
    assert!(
        !all.iter().any(|e| e.focused),
        "no other field gets the caret"
    );
    // What means nothing is not saved, and the cell says so.
    ui.lists(Do::Edit(id.clone(), "cents".into()));
    ui.keys("a lot");
    ui.key(Key::Enter);
    assert!(
        ui.s()
            .crm
            .lists
            .cell
            .as_ref()
            .unwrap()
            .entry
            .wrong
            .is_some()
    );
    assert!(ui.has("crm-offers"));
    ui.key(Key::Escape);
    assert_eq!(ui.deal(&id).cents, Some(1_250_000));
    ui.keys("z");
    assert_ne!(ui.deal(&id).cents, Some(1_250_000), "one undo");
}

#[test]
fn f2_and_a_few_letters_pick_a_value() {
    let mut ui = Ui::new(Screen::Contacts);
    ui.key(Key::Down);
    let id = ui.s().crm_cur().to_owned();
    let columns = ui.s().crm_columns();
    let at = columns.iter().position(|c| c == "owner").unwrap();
    // The first press shows where the cursor stands.
    (0..=at).for_each(|_| ui.key(Key::Right));
    ui.key(Key::Function(2));
    let who = ui.s().db.who.iter().filter(|w| w.human && !w.gone);
    let who: Vec<_> = who.map(|w| (w.name.clone(), w.id.clone())).collect();
    let now = ui.s().db.contact(&id).unwrap().clone();
    let (name, to) = who.iter().find(|w| w.1 != now.owner).unwrap();
    ui.keys(name);
    ui.key(Key::Enter);
    assert!(ui.s().crm.lists.cell.is_none());
    assert_eq!(ui.s().db.contact(&id).unwrap().owner, *to);
}

/// The server refuses a shared deal that points at a private company, so its cell offers none.
#[test]
fn a_cell_offers_only_what_the_server_takes() {
    let mut ui = Ui::table(Screen::Deals);
    let deal = RecordId::new(CrmKind::Deal, &*ui.ids()[0]);
    let there = ui.deal(&deal.id).companies.clone();
    let all = ui.s().db.companies.iter();
    let firm = all.map(|c| (RecordId::new(CrmKind::Company, &*c.id), c.name.clone()));
    let mut firm = firm.filter(|(r, _)| !json!(there).to_string().contains(&r.id));
    let (firm, name) = firm.next().unwrap();
    let hide = |ui: &mut Ui, r: &RecordId| {
        let hide = json!({"scope": "private"});
        ui.rt.update(|s, _| s.save_record("Hidden", r, hide, None));
    };
    let offers = |ui: &mut Ui| {
        ui.lists(Do::Edit(deal.id.clone(), "companies".into()));
        ui.keys(&name);
        let found = ui.s().crm_offers().iter().any(|c| c.text == name);
        ui.key(Key::Escape);
        found
    };
    assert!(offers(&mut ui));
    hide(&mut ui, &firm);
    assert!(!offers(&mut ui));
    hide(&mut ui, &deal);
    assert!(offers(&mut ui), "the same people see both");
}

#[test]
fn several_get_one_value_and_one_undo_takes_it_back() {
    let mut ui = Ui::new(Screen::Companies);
    let ids = ui.ids();
    ui.key(Key::Down);
    ui.lists(Do::Pick(ids[1].clone()));
    ui.lists(Do::PickTo(ids[4].clone()));
    assert_eq!(ui.s().crm.lists.sel.len(), 4);
    assert!(ui.has("crm-bulk"));
    let before: Vec<_> = ids[1..5]
        .iter()
        .map(|id| ui.s().db.company(id).unwrap().lifecycle)
        .collect();
    ui.click("crm-bulk-lifecycle");
    assert!(
        matches!(ui.s().ov, Some(Overlay::Menu { .. })),
        "{:?}",
        ui.s().ov
    );
    ui.run(Act::CloseOverlay);
    let all: Vec<_> = ids[1..5]
        .iter()
        .map(|id| RecordId::new(CrmKind::Company, &**id))
        .collect();
    ui.lists(Do::Set("lifecycle", all, serde_json::json!("evangelist")));
    let now = |ui: &Ui| -> Vec<_> {
        ids[1..5]
            .iter()
            .map(|id| ui.s().db.company(id).unwrap().lifecycle)
            .collect()
    };
    assert!(
        now(&ui)
            .iter()
            .all(|l| *l == Some(zack_proto::Lifecycle::Evangelist))
    );
    ui.keys("z");
    assert_eq!(now(&ui), before);
    // And all of them can go at once.
    ui.click("crm-bulk-remove");
    assert_eq!(ui.ids().len(), ids.len() - 4);
    assert!(ui.s().crm.lists.sel.is_empty());
    ui.keys("z");
    assert_eq!(ui.ids().len(), ids.len());
}

#[test]
fn a_line_adds_somebody_with_a_company() {
    let mut ui = Ui::new(Screen::Contacts);
    let before = (ui.s().db.contacts.len(), ui.s().db.companies.len());
    ui.keys("n");
    assert!(ui.s().crm.lists.add.focused, "the caret is in the line");
    ui.keys("Vera Lind, vera@lind-moebel.example, Lind GmbH");
    assert_eq!(ui.s().crm.lists.add.text.len(), 46);
    ui.key(Key::Enter);
    assert_eq!(
        (ui.s().db.contacts.len(), ui.s().db.companies.len()),
        (before.0 + 1, before.1 + 1)
    );
    let c = ui
        .s()
        .db
        .contacts
        .iter()
        .find(|c| c.name == "Vera Lind")
        .unwrap()
        .clone();
    assert_eq!(c.email, "vera@lind-moebel.example");
    let company = ui.s().db.company(&c.companies[0]).unwrap();
    assert_eq!(&*company.name, "Lind GmbH");
    // The same address again: nobody is made twice.
    ui.keys("Vera, vera@lind-moebel.example");
    assert!(ui.has("crm-already") && !ui.has("crm-anyway"));
    ui.key(Key::Enter);
    assert_eq!(ui.s().db.contacts.len(), before.0 + 1);
    assert_eq!(ui.s().peeked().map(|r| &*r.id), Some(&*c.id));
}

#[test]
fn a_line_adds_a_deal_with_its_amount() {
    let mut ui = Ui::new(Screen::Deals);
    ui.keys("n");
    ui.keys("Website, 4200, Example GmbH");
    ui.key(Key::Enter);
    let db = &ui.s().db;
    let d = db.deals.iter().find(|d| &*d.name == "Website").unwrap();
    assert_eq!(d.cents, Some(420_000));
    let first = d.companies.iter().flatten().next().unwrap().to_string();
    assert!(db.company(&first).unwrap().name.starts_with("Example"));
    assert_eq!(d.stage, db.pipelines[0].stages[0].id);
}

#[test]
fn a_card_goes_to_another_stage_by_hand_and_stays_where_it_was_dropped() {
    let mut ui = Ui::new(Screen::Deals);
    let list = ui.s().crm_list();
    let [from, to] = [0, 1].map(|n| list.columns[n].key.clone());
    let id = ui.cards(&from)[0].clone();
    let below = ui.cards(&to)[0].clone();
    let grip = ui.at(&format!("crm-{id}"));
    let (x, y) = ui.at(&format!("crm-{below}"));
    ui.drag(grip, (x, y + 20.0));
    assert_eq!(ui.deal(&id).stage.to_string(), to);
    assert_eq!(ui.cards(&to)[..2], [below, id.clone()]);
    assert!(ui.s().lift.is_none() && ui.s().crm.lists.aim.is_none());
    ui.keys("z");
    assert_eq!(ui.deal(&id).stage.to_string(), from);
}

#[test]
fn a_stage_that_needs_something_asks_for_it_first() {
    let mut ui = Ui::new(Screen::Deals);
    let lost = ui.stage(StageKind::Lost);
    let id = ui.ids().into_iter().find(|id| {
        let d = ui.deal(id);
        d.reason.is_none() && d.stage != lost.id
    });
    let id = id.unwrap();
    let before = ui.deal(&id).stage;
    ui.lists(Do::Drop(vec![id.clone()], lost.id.to_string(), None));
    use zack_app::state::crm::Sheet as Of;
    let asks = matches!(ui.s().ov, Some(Overlay::Crm(Of::Lists(Sheet::Form))));
    assert!(asks);
    assert_eq!(ui.deal(&id).stage, before, "nothing is saved yet");
    let form = ui.s().crm.lists.form.as_ref().unwrap();
    assert!(matches!(form.what, For::Stage(_)));
    assert_eq!(form.entries.len(), 1);
    // Without a reason it stays open and says so.
    ui.key(Key::Enter);
    let wrong = |ui: &Ui| {
        ui.s()
            .crm
            .lists
            .form
            .as_ref()
            .and_then(|f| f.entries[0].wrong)
    };
    assert!(wrong(&ui).is_some() && ui.s().ov.is_some());
    ui.keys("Too expensive");
    ui.key(Key::Enter);
    assert!(ui.s().ov.is_none());
    let d = ui.deal(&id);
    assert_eq!(
        (d.stage, d.reason.as_deref()),
        (lost.id, Some("Too expensive"))
    );
}

#[test]
fn alt_and_an_arrow_move_the_card_under_the_cursor() {
    let mut ui = Ui::new(Screen::Deals);
    let list = ui.s().crm_list();
    let [first, second] = [0, 1].map(|n| list.columns[n].key.clone());
    let id = ui.cards(&first)[0].clone();
    ui.rt.update(|s, _| s.crm.lists.sel.clear());
    ui.run(Act::Crm(CrmAct::Lists(Do::Pick(id.clone()))));
    ui.lists(Do::Unpick);
    let count = ui.cards(&first).len();
    if count > 1 {
        ui.with(Key::Down, alt());
        assert_eq!(ui.cards(&first)[1], id);
    }
    ui.with(Key::Right, alt());
    assert_eq!(ui.cards(&second)[0], id);
    assert_eq!(ui.s().crm_cur(), id);
}

#[test]
fn a_closed_stage_is_folded_and_opens_with_a_press() {
    let mut ui = Ui::new(Screen::Deals);
    let won = ui.stage(StageKind::Won).id.to_string();
    let deck = format!("crm-cards-{won}");
    assert!(ui.s().crm_folded(&won) && !ui.has(&deck));
    ui.click(&format!("crm-column-{won}"));
    assert!(ui.has(&deck));
}

/// What somebody changed stays on this computer, until it is saved in a view.
#[test]
fn a_changed_view_is_there_the_next_time() {
    let dir = std::env::temp_dir().join(format!("zack-crm-table-{}", std::process::id()));
    let file = dir.join("look");
    let new =
        || State::new(zack_app::demo::db(), Theme::Dark, Accent::Steel).with_prefs(file.clone());
    let mut ui = Ui::of(new(), Screen::Companies, (1440.0, 900.0));
    ui.lists(Do::Tab("mine".into()));
    ui.lists(Do::Sort("name".into()));
    ui.lists(Do::Sort("name".into()));
    ui.lists(Do::Column("owner".into()));
    let columns = ui.s().crm_columns();
    assert!(!columns.iter().any(|c| c == "owner"));
    let mut ui = Ui::of(new(), Screen::Companies, (1440.0, 900.0));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(ui.s().crm_tab(), "mine");
    assert_eq!(ui.s().crm_columns(), columns);
    assert_eq!(ui.s().crm_sort()[0].down, Some(true));
    assert!(ui.s().crm_changed());
    // As a view of its own it belongs to the team or to one person, and the tab is as it was.
    ui.click("crm-view-menu");
    ui.run(Act::CloseOverlay);
    ui.run(Filter::Save.into());
    // The sheet proposes what the filter says.
    ui.keys(", by name");
    ui.key(Key::Enter);
    let name = ui.s().crm_view().map(|v| v.name.to_string());
    assert!(name.is_some_and(|n| n.ends_with(", by name")));
    assert_eq!(ui.s().crm_columns(), columns);
    assert!(!ui.s().crm_changed());
    ui.lists(Do::Tab("mine".into()));
    assert!(!ui.s().crm_changed());
}

#[test]
fn a_header_sorts_by_a_press_and_moves_by_hand() {
    let mut ui = Ui::new(Screen::Companies);
    let columns = ui.s().crm_columns();
    let [first, second] = [1, 2].map(|n| columns[n].clone());
    ui.click(&format!("crm-head-{first}"));
    assert_eq!(
        ui.s().crm_sort().first().map(|x| x.field.to_string()),
        Some(first.clone())
    );
    let (from, to) = (
        ui.at(&format!("crm-head-{first}")),
        ui.at(&format!("crm-head-{second}")),
    );
    ui.drag(from, to);
    assert_eq!(ui.s().crm_columns()[1..3], [second, first.clone()]);
    // Pulled out of the header it goes.
    let from = ui.at(&format!("crm-head-{first}"));
    ui.drag(from, (from.0, from.1 + 120.0));
    assert!(!ui.s().crm_columns().contains(&first));
    // Its edge makes a column wider, and the name always stays the first.
    let (x, y) = ui.at("crm-edge-name");
    let wide = ui.s().crm_wide("name");
    ui.drag((x, y), (x + 60.0, y));
    assert_eq!(ui.s().crm_wide("name"), wide + 60.0);
}

#[test]
fn an_empty_list_says_what_belongs_here() {
    let mut s = State::mock();
    s.db.deals = vec![].into();
    let mut ui = Ui::of(s, Screen::Deals, (1440.0, 900.0));
    assert!(ui.has("crm-empty-add"));
    ui.click("crm-empty-bring");
    assert_eq!(ui.s().screen, Screen::CrmImport);
    let mut ui = Ui::new(Screen::Contacts);
    ui.keys("/");
    ui.keys("nobody at all");
    assert!(ui.ids().is_empty() && !ui.has("crm-empty-add"));
    ui.click("crm-show-all");
    assert!(!ui.ids().is_empty());
}

#[test]
fn the_shift_key_makes_a_range() {
    let mut ui = Ui::new(Screen::Contacts);
    ui.key(Key::Down);
    ui.with(Key::Down, shift());
    ui.with(Key::Down, shift());
    assert_eq!(ui.s().crm.lists.sel.len(), 3);
    ui.key(Key::Escape);
    assert!(ui.s().crm.lists.sel.is_empty());
}

/// Without an order somebody asked for, what is still open stands before what is over.
#[test]
fn deals_that_are_over_come_last() {
    let ui = Ui::table(Screen::Deals);
    let ids = ui.ids();
    let over: Vec<bool> = ids.iter().map(|id| ui.deal(id).closed.is_some()).collect();
    assert!(over.contains(&true) && over.contains(&false));
    assert!(over.is_sorted());
}
