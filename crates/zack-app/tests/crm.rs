//! The frame around the customers of a team: their places in the sidebar, how to get to each screen,
//! and that all of it is gone where a team does not use it.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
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
}
const PLACES: [(&str, &str, Screen); 5] = [
    ("nav-Contacts", "gc", Screen::Contacts),
    ("nav-Companies", "go", Screen::Companies),
    ("nav-Deals", "gd", Screen::Deals),
    ("nav-Tasks", "gj", Screen::Tasks),
    ("nav-Reports", "gr", Screen::Reports),
];
fn company(s: &State) -> RecordId {
    RecordId::new(CrmKind::Company, &*s.db.companies[0].id)
}

#[test]
fn every_place_has_its_line_and_its_keys() {
    let mut ui = Ui::new(State::mock());
    for (line, keys, screen) in PLACES {
        assert!(ui.has(line), "{line}");
        ui.keys(keys);
        assert_eq!(ui.s().screen, screen, "{keys}");
    }
    // They stand together, below the projects and above the views.
    let top = |key: &str| ui.0.find(key).unwrap().1;
    let mut order = vec![top("nav-Projects"), top("crm-fold")];
    order.extend(PLACES.map(|p| top(p.0)));
    order.push(top("nav-Views"));
    assert!(order.is_sorted(), "{order:?}");
    // One press folds them, and what is on screen stays.
    ui.run(Act::Crm(CrmAct::Fold));
    assert!(ui.has("crm-fold") && !PLACES.iter().any(|p| ui.has(p.0)));
    assert_eq!(ui.s().screen, Screen::Reports);
}

#[test]
fn without_this_part_nothing_of_it_is_left() {
    let older = |s: &mut State| s.db.crm = false;
    let off = |s: &mut State| s.db.off = vec![Part::Contacts];
    for (why, without) in [("older", older as fn(&mut State)), ("off", off)] {
        let mut s = State::mock();
        without(&mut s);
        let mut ui = Ui::new(s);
        assert!(!ui.has("crm-fold"), "{why}");
        for (line, keys, _) in PLACES {
            assert!(!ui.has(line), "{why}: {line}");
            ui.keys(keys);
        }
        assert_eq!(ui.s().screen, Screen::Inbox, "{why}");
        // A link or an old button still says what is the matter.
        ui.run(Act::Go(Screen::Deals));
        assert!(ui.s().toast.is_some(), "{why}");
        assert_eq!(ui.s().screen, Screen::Inbox, "{why}");
        ui.run(Act::Palette);
        ui.0.update(|s, _| {
            s.query = rune::TextEdit::new("new deal");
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
    assert_eq!(ui.s().screen, Screen::Record);
    let mut db = ui.s().db.clone();
    db.off = vec![Part::Contacts];
    ui.0.update(|s, _| s.replace_db(db));
    ui.settle();
    assert_eq!(ui.s().screen, Screen::Inbox);
    assert!(
        !ui.s().db.companies.is_empty(),
        "off hides, it deletes nothing"
    );
}

#[test]
fn a_record_opens_beside_the_list_and_on_its_page() {
    let mut ui = Ui::new(State::mock());
    let on = company(ui.s());
    ui.run(Act::Go(Screen::Companies));
    ui.run(Act::Crm(CrmAct::Peek(on.clone())));
    assert!(ui.has("record"));
    assert_eq!(ui.s().peeked(), Some(&on));
    ui.key(Key::Escape);
    assert!(!ui.has("record") && ui.s().screen == Screen::Companies);
    // From one page to the next, and then back to the list it began with.
    ui.run(Act::Crm(CrmAct::Open(on.clone())));
    let deal = ui.s().db.deals_of(&on.id)[0].id.clone();
    ui.run(Act::Crm(CrmAct::Open(RecordId::new(CrmKind::Deal, deal))));
    assert_eq!(ui.s().screen, Screen::Record);
    ui.key(Key::Escape);
    assert_eq!((ui.s().screen, ui.s().record()), (Screen::Companies, None));
    // One that somebody removes takes its page along, and comes back with undo.
    let name = ui.s().db.companies[0].name.clone();
    ui.run(Act::Crm(CrmAct::Open(on.clone())));
    ui.run(Act::Crm(CrmAct::Archive(vec![on.clone()])));
    assert_eq!(ui.s().screen, Screen::Companies);
    assert!(ui.s().db.company(&on.id).is_none());
    ui.keys("z");
    assert_eq!(ui.s().db.company(&on.id).unwrap().name, name);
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
    // Somebody without a project has a page of their own, not one inside a project.
    let person = s.db.contacts.iter().find(|c| c.project.is_empty());
    let person = person.unwrap().clone();
    let first = find(&mut s, &person.name).remove(0);
    s.apply(first.act);
    assert_eq!(s.screen, Screen::Record);
    assert_eq!(
        s.record(),
        Some(&RecordId::new(CrmKind::Contact, &*person.id))
    );
}

/// The sample is what somebody sees first, and the pictures are taken of it.
#[test]
fn the_sample_has_customers() {
    let s = State::mock();
    let db = &s.db;
    let sizes = (db.companies.len(), db.contacts.len(), db.deals.len());
    assert_eq!(sizes, (40, 120, 45));
    assert_eq!((db.pipelines.len(), db.crm_settings.len()), (1, 1));
    assert!(db.fields.len() >= 6 && db.crm_views.len() >= 3 && db.notes.len() > 80);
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
