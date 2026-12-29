//! The page of a contact, a company and a deal, and the same beside a list: fields that change where
//! they stand, what is written down, what belongs together, and the stages of a deal.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
use zack_app::state::crm_record::{Do, Hit, Seek, Tab, Write};
use zack_app::state::{Act, Overlay, Screen, State};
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
    /// The page of this record.
    fn on(r: &RecordId) -> Self {
        let mut ui = Self::sized(State::mock(), (1440.0, 900.0));
        ui.open(r);
        ui
    }
    fn open(&mut self, r: &RecordId) {
        self.run(Act::Crm(CrmAct::Open(r.clone())));
        assert_eq!(self.s().record(), Some(r));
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

#[test]
fn a_field_changes_where_it_stands() {
    let r = contact(&State::mock(), 0);
    let mut ui = Ui::on(&r);
    let role = |ui: &Ui| ui.s().db.contact(&r.id).unwrap().role.clone();
    let before = role(&ui);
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
    assert_eq!(ui.s().crm.record.typing(), Some("email"));
    ui.keys("new@example.com");
    ui.act(Do::Tab(Tab::Calls));
    assert_eq!(ui.s().db.contact(&r.id).unwrap().email, "new@example.com");

    // Escape leaves the field, not the page.
    let phone = |ui: &Ui| ui.s().db.contact(&r.id).unwrap().phone.clone();
    let had = phone(&ui);
    ui.click("field-phone");
    ui.key(Key::Escape);
    assert_eq!(phone(&ui), had);
    assert_eq!(ui.s().screen, Screen::Record);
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
    ui.act(Do::Edit("cents".into()));
    ui.keys("12.500 usd");
    ui.key(Key::Enter);
    let d = ui.s().db.deal(&r.id).unwrap();
    assert_eq!((d.cents, &*d.currency), (Some(1_250_000), "USD"));
    // Nobody loses the name of a record.
    ui.click("field-name");
    ui.0.update(|s, _| s.crm.record.text.clear());
    ui.key(Key::Enter);
    assert!(!ui.s().db.deal(&r.id).unwrap().name.is_empty());
}

#[test]
fn choices_and_switches_need_no_typing() {
    let r = contact(&State::mock(), 0);
    let mut ui = Ui::on(&r);
    ui.act(Do::Rest);
    ui.act(Do::Edit("owner".into()));
    ui.choose("Jonas");
    assert_eq!(ui.s().db.contact(&r.id).unwrap().owner, "jonas");
    let news = |ui: &Ui| json!(ui.s().db.contact(&r.id).unwrap().fields)["newsletter"].clone();
    let before = news(&ui) == true;
    ui.act(Do::Edit("fields.newsletter".into()));
    assert_eq!(news(&ui) == true, !before);
    // An empty field says so, and the rest of them hide behind one line.
    ui.act(Do::Rest);
    assert!(ui.has("record-rest") && !ui.has("field-linkedin"));
    ui.click("record-rest");
    assert!(ui.has("field-linkedin"));
}

#[test]
fn a_call_and_what_comes_next_are_one_step() {
    let r = contact(&State::mock(), 0);
    let mut ui = Ui::on(&r);
    let (notes, tasks) = (ui.s().db.notes.len(), ui.s().db.tasks_of(&r.id).len());
    ui.act(Do::Write(Write::Call));
    ui.keys("Wants an offer");
    ui.click("outcome-connected");
    ui.click("record-when");
    ui.keys("yesterday 14:00");
    ui.click("record-then");
    ui.keys("Send the offer tomorrow 9:30");
    ui.send();
    let all = ui.s().db.notes_of(&r.id);
    let call = all.iter().find(|n| n.text == "Wants an offer").unwrap();
    assert_eq!((call.kind, &*call.outcome), (NoteKind::Call, "connected"));
    assert_eq!(call.direction, Some(Direction::Out));
    let at = call.at.with_timezone(&chrono::Local);
    assert_eq!(at.format("%m-%d %H:%M").to_string(), "12-26 14:00");
    // The company of the person knows about it too.
    let company = ui.s().db.contact(&r.id).unwrap().companies[0].clone();
    assert!(
        call.about
            .contains(&RecordId::new(CrmKind::Company, company))
    );
    let all = ui.s().db.tasks_of(&r.id);
    let task = all.iter().find(|i| i.title == "Send the offer").unwrap();
    assert_eq!(
        (task.task, &*task.due_time),
        (Some(TaskKind::Call), "09:30")
    );
    assert_eq!(task.due.as_ref().unwrap().label, "Dec 28");
    assert_eq!(task.who, ui.s().db.me);
    // Everything is empty for the next one.
    assert!(!ui.s().crm.record.writing && ui.s().crm.record.then.text.is_empty());
    ui.undo();
    assert_eq!(ui.s().db.notes.len(), notes);
    assert_eq!(ui.s().db.tasks_of(&r.id).len(), tasks);
}

#[test]
fn what_is_written_needs_words_or_an_outcome() {
    let r = contact(&State::mock(), 0);
    let mut ui = Ui::on(&r);
    let notes = ui.s().db.notes.len();
    ui.act(Do::Write(Write::Note));
    ui.send();
    assert_eq!(ui.s().db.notes.len(), notes);
    // Nobody picked up: one press is enough.
    ui.act(Do::Write(Write::Call));
    ui.act(Do::Outcome("no_answer"));
    ui.act(Do::Save);
    let all = ui.s().db.notes_of(&r.id);
    assert_eq!(all[0].outcome, "no_answer");
    assert!(!all[0].title.is_empty(), "the server wants words");
    // A call that is still to come is no call.
    ui.act(Do::Write(Write::Call));
    ui.keys("Later");
    ui.0.update(|s, _| s.crm.record.when = rune::TextEdit::new("23:00"));
    ui.send();
    assert_eq!(ui.s().db.notes.len(), notes + 1);
    assert_eq!(ui.s().crm.record.note.text, "Later", "the words stay");
}

#[test]
fn half_typed_words_wait_with_their_record() {
    let s = State::mock();
    let (a, b) = (contact(&s, 0), contact(&s, 1));
    let mut ui = Ui::on(&a);
    ui.keys("n");
    ui.keys("Half a thought");
    ui.open(&b);
    assert!(ui.s().crm.record.note.text.is_empty());
    ui.open(&a);
    assert_eq!(ui.s().crm.record.note.text, "Half a thought");
    ui.act(Do::Save);
    assert_eq!(ui.s().db.notes_of(&a.id)[0].text, "Half a thought");
    assert!(
        ui.s()
            .db
            .notes_of(&b.id)
            .iter()
            .all(|n| n.text != "Half a thought")
    );
}

#[test]
fn an_entry_can_be_corrected_pinned_and_removed() {
    let r = contact(&State::mock(), 0);
    let mut ui = Ui::on(&r);
    ui.act(Do::Write(Write::Note));
    ui.keys("Likes blue");
    ui.send();
    let id = ui.s().db.notes_of(&r.id)[0].id.clone();
    let note = |ui: &Ui| ui.s().db.notes.by_id(&id).cloned();
    assert!(ui.has(&format!("entry-{id}")));
    ui.act(Do::More(id.clone()));
    ui.choose("Edit");
    ui.keys(" and green");
    ui.send();
    assert_eq!(note(&ui).unwrap().text, "Likes blue and green");
    ui.act(Do::More(id.clone()));
    ui.choose("Pin to the top");
    assert!(note(&ui).unwrap().pinned);
    assert_eq!(ui.s().timeline(&r)[0].id, id);
    ui.act(Do::More(id.clone()));
    ui.choose("Remove");
    assert!(note(&ui).is_none());
    ui.undo();
    assert!(note(&ui).is_some());
    // Whoever only looks after the person removes the words of a colleague and never rewrites them.
    ui.0.update(|s, _| {
        s.db.me = "mara".into();
        s.db.contact_mut(&r.id).unwrap().owner = "mara".into();
    });
    ui.act(Do::More(id.clone()));
    let Some(Overlay::Menu(m)) = &ui.s().ov else {
        panic!("no menu")
    };
    let all: Vec<_> = m.items.iter().map(|i| &*i.text).collect();
    assert!(!all.contains(&"Edit") && all.contains(&"Remove"), "{all:?}");
}

#[test]
fn people_companies_and_deals_are_linked_by_typing() {
    let r = contact(&State::mock(), 0);
    let mut ui = Ui::on(&r);
    let companies = |ui: &Ui| ui.s().db.contact(&r.id).unwrap().companies.clone();
    let had = companies(&ui);
    ui.click("link-add-company");
    ui.keys("greenhill");
    ui.key(Key::Enter);
    let now = companies(&ui);
    assert_eq!((now.len(), &now[0]), (had.len() + 1, &had[0]));
    assert!(ui.s().crm.record.seek.is_none());
    // The second one becomes the main one, and then it goes again.
    let second = RecordId::new(CrmKind::Company, &*now[1]);
    ui.act(Do::Main(second.clone()));
    assert_eq!(companies(&ui)[0], second.id);
    ui.act(Do::Unlink(second.clone()));
    assert_eq!(companies(&ui), had);
    // What nobody knows yet is made and linked in one step.
    let count = ui.s().db.companies.len();
    ui.act(Do::Seek(Seek::Of(CrmKind::Company)));
    ui.keys("Quite New Ltd");
    ui.key(Key::Enter);
    assert_eq!(ui.s().db.companies.len(), count + 1);
    assert_eq!(companies(&ui).len(), had.len() + 1);
    ui.undo();
    assert_eq!((ui.s().db.companies.len(), companies(&ui)), (count, had));
    // A deal of this person belongs to them and to their company.
    ui.act(Do::Seek(Seek::Of(CrmKind::Deal)));
    ui.keys("Two terminals");
    ui.key(Key::Enter);
    let deals = ui.s().db.deals_of(&r.id);
    let new = deals.iter().find(|d| d.name == "Two terminals").unwrap();
    assert!(new.companies.iter().flatten().count() == 1 && new.owner.is_some());
}

/// A contact that somebody archived is still in the deal: a link more or less takes nobody else out.
#[test]
fn a_link_leaves_the_archived_ones_where_they_are() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let people = |ui: &Ui| -> Vec<String> {
        let d = ui.s().db.deal(&r.id).unwrap();
        d.contacts.iter().flatten().map(|c| c.to_string()).collect()
    };
    let wire = |ui: &Ui, n| wire_id(&contact(ui.s(), n).id).to_string();
    let all = [wire(&ui, 0), wire(&ui, 1), wire(&ui, 2)];
    ui.0.update(|s, _| s.save_record("Set", &r, json!({ "contacts": all }), None));
    let away = contact(ui.s(), 1);
    ui.0.update(|s, _| s.save_record("Gone", &away, json!({"archived": true}), None));
    let new = contact(ui.s(), 5);
    ui.act(Do::Seek(Seek::Of(CrmKind::Contact)));
    let name = ui.s().db.contact(&new.id).unwrap().name.clone();
    ui.keys(&name);
    ui.key(Key::Enter);
    let new = wire_id(&new.id).to_string();
    let [a, b, c] = all;
    assert_eq!(people(&ui), [&*a, &b, &c, &new]);
    let third = contact(ui.s(), 1);
    assert_eq!(wire_id(&third.id).to_string(), c);
    ui.act(Do::Main(third.clone()));
    assert_eq!(people(&ui), [&*c, &a, &b, &new]);
    ui.act(Do::Unlink(third));
    assert_eq!(people(&ui), [&*a, &b, &new]);
}

/// The server refuses a shared record that points at a private one, and a company above itself. So
/// neither is offered.
#[test]
fn only_what_can_be_linked_is_offered() {
    let mut ui = Ui::on(&deal(&State::mock(), true));
    let r = ui.s().record().unwrap().clone();
    let scope = |ui: &mut Ui, r: &RecordId, scope: &str| {
        let scope = json!({ "scope": scope });
        ui.0.update(|s, _| s.save_record("Seen by", r, scope, None));
    };
    let offers = |ui: &mut Ui, on: &RecordId, seek: Seek, name: &str| {
        ui.open(on);
        ui.act(Do::Seek(seek));
        ui.keys(name);
        let found = ui
            .s()
            .hits()
            .contains(&Hit::Record(find(ui.s(), seek, name)));
        ui.act(Do::Seek(seek));
        found
    };
    fn find(s: &State, seek: Seek, name: &str) -> RecordId {
        let kind = seek.kind();
        let id = match kind {
            CrmKind::Contact => s.db.contacts.iter().find(|c| c.name == name).map(|c| &c.id),
            CrmKind::Company => {
                s.db.companies
                    .iter()
                    .find(|c| c.name == name)
                    .map(|c| &c.id)
            }
            _ => s.db.deals.iter().find(|d| d.name == name).map(|d| &d.id),
        };
        RecordId::new(kind, &**id.unwrap())
    }
    let linked = ui.s().linked(&r, CrmKind::Contact);
    let person = (0..).map(|n| contact(ui.s(), n));
    let person = person.into_iter().find(|c| !linked.contains(c)).unwrap();
    let name = ui.s().db.contact(&person.id).unwrap().name.clone();
    let title = ui.s().db.deal(&r.id).unwrap().name.clone();
    let people = Seek::Of(CrmKind::Contact);
    assert!(offers(&mut ui, &r, people, &name));
    scope(&mut ui, &person, "private");
    assert!(!offers(&mut ui, &r, people, &name));
    // From the other side the deal is what would point at the person.
    assert!(!offers(&mut ui, &person, Seek::Of(CrmKind::Deal), &title));
    scope(&mut ui, &r, "private");
    assert!(offers(&mut ui, &r, people, &name));
    assert!(offers(&mut ui, &person, Seek::Of(CrmKind::Deal), &title));

    let firm = |ui: &Ui, n: usize| {
        let c = &ui.s().db.companies[n];
        (RecordId::new(CrmKind::Company, &*c.id), c.name.clone())
    };
    let ((a, name_a), (b, name_b)) = (firm(&ui, 0), firm(&ui, 1));
    assert!(offers(&mut ui, &a, Seek::Parent, &name_b));
    let up = json!({"parent": a.id});
    ui.0.update(|s, _| s.save_record("Under", &b, up, None));
    assert!(!offers(&mut ui, &a, Seek::Parent, &name_b), "a circle");
    assert!(
        !offers(&mut ui, &b, Seek::Of(CrmKind::Company), &name_a),
        "a circle"
    );
    let (c, name_c) = firm(&ui, 2);
    scope(&mut ui, &c, "private");
    assert!(!offers(&mut ui, &a, Seek::Parent, &name_c));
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

/// Drawing a page or a search again asks no record again.
#[test]
fn a_long_list_is_sorted_and_searched_once() {
    let mut s = State::mock();
    let one = s.db.contacts[0].clone();
    let many = (0..20_000).map(|n| {
        let mut c = (*one).clone();
        c.id = uuid::Uuid::from_u128(n + 1).to_string();
        c.name = format!("Person {n}");
        std::sync::Arc::new(c)
    });
    s.db.contacts.extend(many);
    let r = RecordId::new(CrmKind::Contact, &*one.id);
    s.apply(Act::Crm(CrmAct::Open(r.clone())));
    let once_each = |what: &str, ask: &dyn Fn()| {
        let first = std::time::Instant::now();
        ask();
        let first = first.elapsed();
        let again = std::time::Instant::now();
        (0..50).for_each(|_| ask());
        let again = again.elapsed();
        assert!(again < first * 10, "{what}: {first:?}, then {again:?}");
    };
    once_each("the arrows", &|| drop(s.around(&r)));
    let on = deal(&s, true);
    s.apply(Act::Crm(CrmAct::Open(on)));
    s.apply(Act::Crm(CrmAct::Record(Do::Seek(Seek::Of(
        CrmKind::Contact,
    )))));
    s.crm.record.find = rune::TextEdit::new("Person 12");
    once_each("the search for a link", &|| drop(s.hits()));
}

#[test]
fn a_person_is_added_to_a_company_with_their_address() {
    let s = State::mock();
    let r = RecordId::new(CrmKind::Company, &*s.db.companies[6].id);
    let mut ui = Ui::on(&r);
    let had = ui.s().db.people_of(&r.id).len();
    ui.act(Do::Seek(Seek::Of(CrmKind::Contact)));
    ui.keys("Anna Berg, anna.berg@example.com");
    ui.key(Key::Enter);
    let all = ui.s().db.people_of(&r.id);
    assert_eq!(all.len(), had + 1);
    let anna = all.iter().find(|c| c.name == "Anna Berg").unwrap();
    assert_eq!(anna.email, "anna.berg@example.com");
}

#[test]
fn one_press_moves_a_deal() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let before = ui.s().db.deal(&r.id).unwrap().stage;
    ui.click("stage-3");
    let line = ui.s().db.pipelines[0].clone();
    assert_eq!(ui.s().db.deal(&r.id).unwrap().stage, line.stages[3].id);
    ui.undo();
    assert_eq!(ui.s().db.deal(&r.id).unwrap().stage, before);
    ui.keys("s");
    ui.choose(&line.stages[1].name);
    assert_eq!(ui.s().db.deal(&r.id).unwrap().stage, line.stages[1].id);
}

#[test]
fn a_stage_asks_for_what_it_needs() {
    let r = deal(&State::mock(), true);
    let mut ui = Ui::on(&r);
    let lost = ui.s().db.pipelines[0].stages[6].id;
    let before = ui.s().db.deal(&r.id).unwrap().stage;
    ui.click("stage-6");
    assert!(matches!(ui.s().ov, Some(Overlay::Crm(_))));
    assert_eq!(ui.s().db.deal(&r.id).unwrap().stage, before);
    // Without a reason it does not move.
    ui.send();
    assert_eq!(ui.s().db.deal(&r.id).unwrap().stage, before);
    assert_eq!(ui.s().crm.record.filling(), Some("reason"));
    ui.keys("Too expensive");
    ui.send();
    let d = ui.s().db.deal(&r.id).unwrap();
    assert_eq!(
        (d.stage, d.reason.as_deref()),
        (lost, Some("Too expensive"))
    );
    assert!(ui.s().ov.is_none() && d.closed.is_some());
    ui.undo();
    let d = ui.s().db.deal(&r.id).unwrap();
    assert_eq!((d.stage, d.reason.as_deref()), (before, None));
    // Somebody who closes the dialog moved nothing, and the page edits its own fields again.
    ui.click("stage-6");
    ui.key(Key::Escape);
    assert_eq!(ui.s().db.deal(&r.id).unwrap().stage, before);
    ui.click("field-cents");
    assert_eq!(ui.s().crm.record.typing(), Some("cents"));
}

#[test]
fn the_arrows_go_through_the_list_somebody_came_from() {
    let mut ui = Ui::sized(State::mock(), (1440.0, 900.0));
    let list: Vec<RecordId> = [4, 2, 7].map(|n| contact(ui.s(), n)).into();
    let order = list.clone();
    ui.0.update(|s, _| s.crm.record.around = order);
    ui.run(Act::Crm(CrmAct::Open(list[0].clone())));
    ui.key(Key::Down);
    assert_eq!(ui.s().record(), Some(&list[1]));
    ui.keys("j");
    assert_eq!(ui.s().record(), Some(&list[2]));
    ui.key(Key::Down);
    assert_eq!(ui.s().record(), Some(&list[2]), "the last one");
    ui.keys("k");
    assert_eq!(ui.s().record(), Some(&list[1]));
}

#[test]
fn beside_a_list_it_does_the_same() {
    let mut ui = Ui::sized(State::mock(), (1440.0, 900.0));
    ui.run(Act::Go(Screen::Deals));
    let r = deal(ui.s(), true);
    ui.run(Act::Crm(CrmAct::Peek(r.clone())));
    ui.keys("n");
    ui.keys("From the side");
    ui.send();
    let all = ui.s().db.notes_of(&r.id);
    assert_eq!(all[0].text, "From the side");
    // The people and the company of the deal know about it too.
    let kinds: Vec<CrmKind> = all[0].about.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [CrmKind::Contact, CrmKind::Company, CrmKind::Deal]);
    ui.click("stage-2");
    let line = &ui.s().db.pipelines[0];
    assert_eq!(ui.s().db.deal(&r.id).unwrap().stage, line.stages[2].id);
}

/// The board moves deals too, and there no record is open.
#[test]
fn the_dialog_of_a_stage_works_without_a_page() {
    let mut ui = Ui::sized(State::mock(), (1440.0, 900.0));
    ui.run(Act::Go(Screen::Deals));
    let r = deal(ui.s(), true);
    let lost = ui.s().db.pipelines[0].stages[6].id;
    let to = r.clone();
    ui.0.update(|s, tx| {
        s.to_stage(&to, lost);
        tx.focus("record-field", false);
    });
    ui.settle();
    ui.keys("Too late");
    ui.send();
    let d = ui.s().db.deal(&r.id).unwrap();
    assert_eq!((d.stage, d.reason.as_deref()), (lost, Some("Too late")));
}

/// Every kind of record with every tab: nothing panics, and there is always a place to write.
fn pages(width: f32) {
    let mut ui = Ui::sized(State::mock(), (width, 844.0));
    let s = ui.s();
    let deals = [deal(s, true), deal(s, false)];
    let company = RecordId::new(CrmKind::Company, &*s.db.companies[13].id);
    // Nothing ever happened with this one.
    let new =
        s.db.contacts
            .iter()
            .find(|c| s.db.notes_of(&c.id).is_empty());
    let new = RecordId::new(CrmKind::Contact, &*new.unwrap().id);
    for r in deals.into_iter().chain([company, new, contact(ui.s(), 0)]) {
        ui.0.update(|s, tx| s.run(Act::Crm(CrmAct::Open(r.clone())), tx));
        for tab in Tab::ALL {
            let act = Act::Crm(CrmAct::Record(Do::Tab(tab)));
            ui.0.update(|s, tx| s.run(act, tx));
            ui.0.frame(DT);
        }
        assert!(ui.has("record-note"), "{r:?} at {width}");
        // On a wide page the fields and what is linked have room to be read.
        if width >= 1440.0 {
            for side in ["facts", "links"] {
                let [_, _, w, _] = ui.rect(&format!("record-{side}-{}", r.id));
                assert!((256.0..=340.0).contains(&w), "{side} is {w} wide");
            }
        }
    }
    // The longest form of all, on the page and beside the list.
    let r = contact(ui.s(), 0);
    for open in [CrmAct::Open(r.clone()), CrmAct::Peek(r)] {
        if matches!(open, CrmAct::Peek(_)) {
            ui.run(Act::Go(Screen::Contacts));
        }
        ui.run(Act::Crm(open));
        ui.act(Do::Write(Write::Call));
        let [_, _, w, _] = ui.rect("record-then");
        assert!(w >= 120.0, "the next step has {w} at {width}");
        for key in ["record-save", "record-note", "record-then"] {
            let [x, _, w, _] = ui.rect(key);
            assert!(x >= 0.0 && x + w <= width, "{key} at {width}");
        }
    }
}
#[test]
fn every_page_fits_a_phone() {
    pages(390.0);
}
#[test]
fn every_page_fits_a_small_window() {
    pages(960.0);
}
#[test]
fn every_page_fits_a_large_window() {
    pages(1440.0);
}
