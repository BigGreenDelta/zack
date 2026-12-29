//! An open customer: facts that change where they stand, its people, what comes next, and what is
//! written down in the box.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use std::sync::Arc;
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
use zack_app::state::crm_record::{Adding, Do, Write};
use zack_app::state::{Act, Overlay, State};
use zack_app::{keys, views};

const DT: f64 = 1.0 / 60.0;

struct Ui(Runtime<State>);
impl Ui {
    fn sized(s: State, size: (f32, f32)) -> Self {
        let mut rt = Runtime::new(s, views::view, size, Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        let mut ui = Self(rt);
        ui.settle();
        ui
    }
    /// The panel of this record.
    fn on(r: &RecordId) -> Self {
        let mut ui = Self::sized(State::mock(), (1440.0, 900.0));
        ui.open(r);
        ui
    }
    fn open(&mut self, r: &RecordId) {
        self.run(Act::Crm(CrmAct::Open(r.clone())));
        assert_eq!(self.s().record(), self.s().db.row_of(r));
    }
    /// Everything that moves is there after half a second. The caret blinks for ever.
    fn settle(&mut self) {
        for _ in 0..8 {
            if !self.0.frame(1.0 / 15.0) {
                break;
            }
        }
    }
    /// Left, top, width and height.
    fn rect(&self, key: &str) -> [f32; 4] {
        let all = self.0.elements();
        let e = all.iter().find(|e| e.key.as_deref() == Some(key));
        e.unwrap_or_else(|| panic!("no {key}")).rect
    }
    fn s(&self) -> &State {
        &self.0.state
    }
    fn run(&mut self, act: Act) {
        self.0.update(|s, tx| s.run(act, tx));
        self.settle();
    }
    fn act(&mut self, act: Do) {
        self.run(Act::Crm(CrmAct::Record(act)));
    }
    fn key_with(&mut self, key: Key, mods: Mods) {
        self.0.key(KeyEvent { key, mods });
        self.settle();
    }
    fn key(&mut self, key: Key) {
        self.key_with(key, Mods::default());
    }
    fn send(&mut self) {
        let mods = Mods {
            cmd: true,
            ..Mods::default()
        };
        self.key_with(Key::Enter, mods);
    }
    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            let (key, mods) = (Key::Text(c.into()), Mods::default());
            self.0.key(KeyEvent { key, mods });
            self.0.frame(DT);
        }
        self.settle();
    }
    fn click(&mut self, key: &str) {
        let at = self.0.find(key);
        let (x, y) = at.unwrap_or_else(|| panic!("{key} is not on screen"));
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.settle();
    }
    fn has(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }
    /// Chooses the entry with these words in the open menu.
    fn choose(&mut self, text: &str) {
        let Some(Overlay::Menu(m)) = &self.s().ov else {
            panic!("no menu for {text}")
        };
        let item = m.items.iter().position(|i| i.text == text);
        let item = item.unwrap_or_else(|| panic!("{text} is not in the menu"));
        self.run(Act::MenuRun(item));
    }
    fn undo(&mut self) {
        self.run(Act::Undo { sure: false });
    }
}
/// Somebody in a company, whose customer is a deal or that company.
fn contact(s: &State, n: usize) -> RecordId {
    let c = s.db.contacts.iter().filter(|c| !c.companies.is_empty());
    let c = c.filter(|c| c.project.is_empty()).nth(n).unwrap();
    RecordId::new(CrmKind::Contact, &*c.id)
}
fn deal(s: &State, open: bool) -> RecordId {
    let d = s.db.deals.iter().find(|d| {
        let stage = s.db.deal_stage(d).unwrap();
        (stage.kind == StageKind::Open) == open
    });
    RecordId::new(CrmKind::Deal, &*d.unwrap().id)
}
/// A press on the name shows everything about a person, and each of it changes where it stands.
#[test]
fn a_person_changes_where_they_stand() {
    let r = contact(&State::mock(), 0);
    let mut ui = Ui::on(&r);
    let role = |ui: &Ui| ui.s().db.contact(&r.id).unwrap().role.clone();
    let before = role(&ui);
    // Whoever comes for a person finds them unfolded.
    assert!(ui.has("field-role"));
    ui.act(Do::Who(r.id.clone()));
    assert!(!ui.has("field-role"));
    ui.act(Do::Who(r.id.clone()));
    ui.click("field-role");
    assert!(ui.has("record-field"));
    // All of it is marked, so typing replaces it.
    ui.keys("Head of sales");
    ui.key(Key::Enter);
    assert!(!ui.has("record-field"));
    assert_eq!(role(&ui), "Head of sales");
    ui.undo();
    assert_eq!(role(&ui), before);

    // Tab saves and goes on to the next one, and a click elsewhere saves as well.
    ui.click("field-role");
    ui.keys("Buyer 2");
    ui.key(Key::Tab);
    assert_eq!(role(&ui), "Buyer 2");
    assert_eq!(ui.s().crm.record.typing(&r), Some("email"));
    ui.keys("new@example.com");
    ui.act(Do::Older);
    assert_eq!(ui.s().db.contact(&r.id).unwrap().email, "new@example.com");

    // Escape leaves the field, not the panel.
    let phone = |ui: &Ui| ui.s().db.contact(&r.id).unwrap().phone.clone();
    let had = phone(&ui);
    ui.click("field-phone");
    ui.key(Key::Escape);
    assert_eq!(phone(&ui), had);
    assert!(ui.s().record().is_some());
}

#[test]
fn what_means_nothing_is_never_saved() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let cents = |ui: &Ui| ui.s().db.deal(&r.id).unwrap().cents;
    let before = cents(&ui);
    ui.click("field-cents");
    ui.keys("a lot");
    ui.key(Key::Enter);
    assert!(ui.s().toast.is_some() && ui.has("record-field"), "it stays");
    assert_eq!(cents(&ui), before);
    ui.act(Do::Edit(r.clone(), "cents".into()));
    ui.keys("12.500 usd");
    ui.key(Key::Enter);
    let d = ui.s().db.deal(&r.id).unwrap();
    assert_eq!((d.cents, &*d.currency), (Some(1_250_000), "USD"));
}

/// The name on top is the one of the company, edited like the title of an issue.
#[test]
fn the_name_on_top_is_the_one_of_the_company() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let firm = ui.s().db.customer_at(&r.id).unwrap().firm.unwrap().clone();
    let name = |ui: &Ui| ui.s().db.company(&firm.id).unwrap().name.clone();
    let deal = ui.s().db.deal(&r.id).unwrap().name.clone();
    assert_eq!(ui.s().title_edit.text, firm.name);
    ui.click("issue-title");
    ui.0.update(|s, _| s.title_edit = rune::TextEdit::new("Lind GmbH"));
    ui.key(Key::Enter);
    ui.0.update(|s, _| s.commit_inspector());
    assert_eq!(name(&ui), "Lind GmbH");
    assert_eq!(ui.s().db.deal(&r.id).unwrap().name, deal);
    ui.undo();
    assert_eq!(name(&ui), firm.name);
    // Nobody loses the name.
    ui.0.update(|s, _| {
        s.title_edit = rune::TextEdit::new("  ");
        s.commit_inspector();
    });
    assert_eq!(name(&ui), firm.name);
}

/// Beside the stage, who is in charge, the project and the amount nothing stands there unasked.
#[test]
fn own_fields_wait_behind_one_press() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let own = "field-fields.terminals";
    assert!(ui.has("prop-Status") && ui.has("prop-Who") && ui.has("field-cents"));
    assert!(ui.has("all-Fact") && !ui.has(own));
    ui.click("all-Fact");
    let n = json!(ui.s().db.deal(&r.id).unwrap().fields)["terminals"].as_f64();
    let [x, y, w, h] = ui.rect(own);
    let all = ui.0.elements();
    let inside = |r: &[f32; 4]| r[0] >= x && r[0] < x + w && r[1] >= y && r[1] < y + h;
    let texts = all.iter().filter(|e| inside(&e.rect));
    let texts: Vec<_> = texts.filter_map(|e| e.text.clone()).collect();
    assert_eq!(texts, ["Terminals".into(), n.unwrap().to_string()]);
    ui.click("all-Fact");
    assert!(!ui.has(own));
    // What somebody fills in stays in sight.
    ui.act(Do::Edit(r.clone(), "fields.terminals".into()));
    ui.keys("3");
    ui.key(Key::Enter);
    assert!(ui.has(own));
    // Without one there is nothing to press.
    let mut s = State::mock();
    let alone =
        s.db.contacts
            .iter()
            .find(|c| s.db.customer_at(&c.id).is_some());
    let alone = Contact {
        id: "ct-alone".into(),
        companies: vec![],
        ..(**alone.unwrap()).clone()
    };
    let r = RecordId::new(CrmKind::Contact, &*alone.id);
    s.db.contacts.push(alone.into());
    let mut ui = Ui::sized(s, (1440.0, 900.0));
    ui.open(&r);
    assert!(ui.has("prop-Status") && !ui.has("all-Fact"));
}

/// What a customer has no word for hides behind one press.
#[test]
fn the_plus_offers_what_is_empty() {
    let s = State::mock();
    let none = s.db.deals.iter().find(|d| d.cents.is_none()).unwrap();
    let r = RecordId::new(CrmKind::Deal, &*none.id);
    let mut ui = Ui::on(&r);
    assert!(!ui.has("field-cents"));
    ui.click("prop-more");
    let Some(Overlay::Menu(m)) = &ui.s().ov else {
        panic!("no menu")
    };
    let amount = m.items[0].text.clone();
    ui.choose(&amount);
    ui.keys("1200");
    ui.key(Key::Enter);
    assert_eq!(ui.s().db.deal(&r.id).unwrap().cents, Some(120_000));
    assert!(ui.has("field-cents"));
    // A switch of the team's own turns with a press.
    let who = contact(ui.s(), 0);
    let news = |ui: &Ui| json!(ui.s().db.contact(&who.id).unwrap().fields)["newsletter"] == true;
    let before = news(&ui);
    ui.act(Do::Edit(who.clone(), "fields.newsletter".into()));
    assert_eq!(news(&ui), !before);
}

#[test]
fn a_call_and_what_comes_next_are_one_step() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let steps = |ui: &Ui| {
        ui.s()
            .db
            .customer_at(&r.id)
            .unwrap()
            .steps(&ui.s().db)
            .len()
    };
    let (notes, had) = (ui.s().db.notes.len(), steps(&ui));
    assert!(!ui.has("record-then"), "only as soon as somebody writes");
    ui.act(Do::Write(Write::Call));
    ui.keys("Wants an offer");
    ui.click("record-then");
    ui.keys("Send the offer tomorrow 9:30");
    ui.send();
    let all = ui.s().db.notes_of(&r.id);
    let call = all.iter().find(|n| n.text == "Wants an offer").unwrap();
    assert_eq!((call.kind, &*call.outcome), (NoteKind::Call, "connected"));
    assert_eq!(call.direction, Some(Direction::Out));
    // The company and whom one talks to know about it too.
    let kinds: Vec<CrmKind> = call.about.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [CrmKind::Contact, CrmKind::Company, CrmKind::Deal]);
    let all = ui.s().db.tasks_of(&r.id);
    let task = all.iter().find(|i| i.title == "Send the offer").unwrap();
    assert_eq!(task.due_time, "09:30");
    assert_eq!(task.due.as_ref().unwrap().label, "Dec 28");
    assert_eq!(task.who, ui.s().db.me);
    assert_eq!(steps(&ui), had + 1);
    // Everything is empty for the next one.
    let x = &ui.s().crm.record;
    assert!(ui.s().comment.text.is_empty() && x.then.text.is_empty());
    assert_eq!(x.write, Write::Note);
    ui.undo();
    assert_eq!((ui.s().db.notes.len(), steps(&ui)), (notes, had));
}

#[test]
fn what_is_written_needs_words_or_an_unanswered_call() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let notes = ui.s().db.notes.len();
    ui.run(Act::Comment);
    ui.act(Do::Write(Write::Call));
    ui.run(Act::Comment);
    assert_eq!(ui.s().db.notes.len(), notes);
    // Nobody picked up: that is all there is to say.
    ui.act(Do::Write(Write::Unreached));
    ui.send();
    let all = ui.s().timeline(&ui.s().db.customer_at(&r.id).unwrap())[0].clone();
    assert_eq!(all.outcome, "no_answer");
    assert!(!all.title.is_empty(), "the server wants words");
}

/// The box asks why as long as nobody said it. No dialog stands in the way.
#[test]
fn a_lost_customer_is_asked_for_the_reason_in_the_box() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let line = ui.s().db.pipelines[0].clone();
    let before = ui.s().db.deal(&r.id).unwrap().stage;
    assert!(!ui.s().asks_why());
    ui.click("prop-Status");
    ui.choose(&line.stages[4].name);
    assert!(ui.s().ov.is_none());
    assert_eq!(ui.s().db.deal(&r.id).unwrap().stage, line.stages[4].id);
    assert!(ui.s().asks_why());
    ui.0.update(|s, _| s.comment = rune::TextEdit::new("Too expensive"));
    ui.run(Act::Comment);
    assert!(!ui.s().asks_why());
    ui.undo();
    ui.undo();
    assert_eq!(ui.s().db.deal(&r.id).unwrap().stage, before);
}

#[test]
fn half_typed_words_wait_with_their_customer() {
    let s = State::mock();
    let (a, b) = (deal(&s, true), deal(&s, false));
    let mut ui = Ui::on(&a);
    ui.keys("n");
    ui.keys("Half a thought");
    ui.act(Do::Write(Write::Meeting));
    ui.0.update(|s, _| s.crm.record.then = rune::TextEdit::new("Call"));
    ui.open(&b);
    let x = &ui.s().crm.record;
    assert!(ui.s().comment.text.is_empty() && x.then.text.is_empty());
    assert_eq!(x.write, Write::Note);
    ui.open(&a);
    let x = &ui.s().crm.record;
    assert_eq!(
        (&*ui.s().comment.text, &*x.then.text),
        ("Half a thought", "Call")
    );
    assert_eq!(x.write, Write::Meeting);
    ui.run(Act::Comment);
    let has = |r: &RecordId| {
        let all = ui.s().db.notes_of(&r.id);
        all.iter().any(|n| n.text == "Half a thought")
    };
    assert!(has(&a) && !has(&b));
}

#[test]
fn an_entry_can_be_corrected_and_removed() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    ui.keys("n");
    ui.keys("Likes blue");
    ui.send();
    let all = ui.s().db.notes_of(&r.id);
    let id = all
        .iter()
        .find(|n| n.text == "Likes blue")
        .unwrap()
        .id
        .clone();
    let note = |ui: &Ui| ui.s().db.notes.by_id(&id).cloned();
    assert!(ui.has(&format!("entry-{id}")));
    ui.act(Do::More(id.clone()));
    ui.choose("Edit");
    ui.keys(" and green");
    ui.send();
    assert_eq!(note(&ui).unwrap().text, "Likes blue and green");
    ui.act(Do::More(id.clone()));
    ui.choose("Remove");
    assert!(note(&ui).is_none());
    ui.undo();
    assert!(note(&ui).is_some());
    // Whoever only looks after the customer removes the words of a colleague and never rewrites them.
    ui.0.update(|s, _| {
        s.db.me = "mara".into();
        s.save_record("", &r, json!({"owner": wire_id("mara").to_string()}), None);
    });
    ui.act(Do::More(id.clone()));
    let Some(Overlay::Menu(m)) = &ui.s().ov else {
        panic!("no menu")
    };
    let all: Vec<_> = m.items.iter().map(|i| &*i.text).collect();
    assert!(!all.contains(&"Edit") && all.contains(&"Remove"), "{all:?}");
}

#[test]
fn a_person_and_a_step_are_added_with_one_line() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let firm = ui
        .s()
        .db
        .customer_at(&r.id)
        .unwrap()
        .firm
        .unwrap()
        .id
        .clone();
    let had = ui.s().db.people_of(&firm).len();
    ui.click("add-Person");
    ui.keys("Anna Berg, anna.berg@example.com, 030 5550199");
    ui.key(Key::Enter);
    let all = ui.s().db.people_of(&firm);
    assert_eq!(all.len(), had + 1);
    let anna = all.iter().find(|c| c.name == "Anna Berg").unwrap();
    assert_eq!(
        (&*anna.email, &*anna.phone),
        ("anna.berg@example.com", "030 5550199")
    );
    // The caret waits for the next one, and an empty line goes.
    assert!(ui.s().crm.record.line.focused);
    ui.key(Key::Enter);
    assert!(!ui.has("record-line"));
    // Whoever has that address already is the same person.
    let known = ui
        .s()
        .db
        .contacts
        .iter()
        .find(|c| !c.email.is_empty() && !c.companies.contains(&firm));
    let (id, mail) = known.map(|c| (c.id.clone(), c.email.clone())).unwrap();
    let count = ui.s().db.contacts.len();
    ui.act(Do::New(Adding::Person));
    ui.keys(&mail);
    ui.key(Key::Enter);
    assert_eq!(ui.s().db.contacts.len(), count);
    assert!(ui.s().db.contact(&id).unwrap().companies.contains(&firm));

    let had = ui.s().db.tasks_of(&r.id).len();
    ui.click("add-Step");
    ui.keys("Send the offer on Friday");
    ui.key(Key::Enter);
    let all = ui.s().db.tasks_of(&r.id);
    assert_eq!(all.len(), had + 1);
    let new = all.iter().find(|i| i.title == "Send the offer").unwrap();
    assert_eq!(new.due.as_ref().unwrap().label, "Jan 1");
    // It is an issue, and opens as one. The way back leads to the customer.
    let id = new.id.clone();
    ui.click(&format!("step-{id}"));
    assert_eq!(ui.s().open.as_ref(), Some(&id));
    assert!(ui.s().record().is_none());
}

/// One press calls and writes. The sample has no real numbers, so there they are only copied.
#[test]
fn a_number_is_one_press_away() {
    let s = State::mock();
    let has = |d: &&Arc<Rec<Deal>>| {
        let c = s.db.customer_at(&d.id).unwrap();
        c.people
            .first()
            .is_some_and(|p| !p.phone.is_empty() && !p.email.is_empty())
    };
    let d = s.db.deals.iter().find(has).unwrap();
    let p = s.db.customer_at(&d.id).unwrap().people[0].clone();
    let mut ui = Ui::on(&RecordId::new(CrmKind::Deal, &*d.id));
    assert!(ui.has(&format!("mail-{}", p.id)));
    ui.click(&format!("call-{}", p.id));
    let digits: String = p.phone.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(ui.s().toast.as_ref().unwrap().text.contains(&digits));
}

/// A second deal of a company is a row of its own beside the first.
#[test]
fn another_deal_is_another_row() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let firm = ui
        .s()
        .db
        .customer_at(&r.id)
        .unwrap()
        .firm
        .unwrap()
        .id
        .clone();
    ui.act(Do::Deal);
    let new = ui.s().record().unwrap();
    assert_ne!(new, r);
    let c = ui.s().db.customer_at(&new.id).unwrap();
    assert_eq!(c.firm.unwrap().id, firm);
    assert_eq!(c.stage.unwrap().id, ui.s().db.pipelines[0].stages[0].id);
    assert!(ui.s().db.customer_at(&r.id).is_some());
}

/// A note about a shared deal that names a private person is hidden from everybody else, and the
/// server refuses such a task. So both name only the deal.
#[test]
fn what_everybody_reads_names_nobody_private() {
    let named = |hidden: &[CrmKind]| {
        let mut s = State::mock();
        let (r, person) = (deal(&s, true), contact(&s, 0));
        let link = json!({"contacts": [wire_id(&person.id).to_string()]});
        s.save_record("Set", &r, link, None);
        for x in [&r, &person] {
            if hidden.contains(&x.kind) {
                s.save_record("Hidden", x, json!({"scope": "private"}), None);
            }
        }
        let mut ui = Ui::sized(s, (1440.0, 900.0));
        ui.open(&r);
        ui.act(Do::Write(Write::Call));
        ui.keys("Likes it");
        ui.click("record-then");
        ui.keys("Send the offer");
        ui.send();
        let db = &ui.s().db;
        let note = db.notes_of(&r.id);
        let note = note.iter().find(|n| n.text == "Likes it").unwrap();
        let task = db.issues.iter().find(|i| i.title == "Send the offer");
        [&note.about, &task.unwrap().about].map(|all| all.contains(&person))
    };
    use CrmKind::{Contact, Deal};
    assert_eq!(named(&[]), [true, true]);
    assert_eq!(named(&[Contact]), [false, false]);
    assert_eq!(named(&[Contact, Deal]), [true, true]);
}

/// Every kind of customer, and the worst there can be: there is always a place to write, and nothing
/// leaves the panel.
fn fits(width: f32) {
    let mut s = State::mock();
    let worst = s.db.worst_customer();
    let mut ui = Ui::sized(s, (width, 844.0));
    let s = ui.s();
    let deals = [deal(s, true), deal(s, false)];
    let company = RecordId::new(CrmKind::Company, &*s.db.companies[13].id);
    // Nothing ever happened with this one.
    let mut all = s.db.contacts.iter();
    let new = all.find(|c| s.db.notes_of(&c.id).is_empty());
    let new = RecordId::new(CrmKind::Contact, &*new.unwrap().id);
    for r in deals.into_iter().chain([company, new, worst]) {
        ui.open(&r);
        ui.act(Do::Write(Write::Unreached));
        for key in [
            "comment",
            "record-write",
            "record-then",
            "issue-title",
            "prop-more",
            "add-Step",
        ] {
            let [x, _, w, _] = ui.rect(key);
            let [left, _, room, _] = ui.rect("inspector");
            assert!(
                x >= left && x + w <= left + room,
                "{key} of {r:?} at {width}"
            );
        }
        let [_, _, w, _] = ui.rect("record-then");
        assert!(w >= 120.0, "the next step has {w} at {width}");
    }
}
#[test]
fn every_panel_fits_its_window() {
    [390.0, 960.0, 1440.0].into_iter().for_each(fits);
}
