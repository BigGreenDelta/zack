//! The day of somebody who sells: what is to be done, the numbers of the team, and how it works.
use rune::{Env, Key, KeyEvent, Mods, Runtime, TextEdit};
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
use zack_app::state::crm_report::{self, Pick, Sheet};
use zack_app::state::crm_tasks::{self, When, Whom};
use zack_app::state::{Act, Overlay, Screen, State};
use zack_app::{keys, views};

const DT: f64 = 1.0 / 60.0;

struct Ui(Runtime<State>);
impl Ui {
    fn at(screen: Screen, width: f32) -> Self {
        let env = Env::new(true, 1.0);
        let mut rt = Runtime::new(State::mock(), views::view, (width, 900.0), env);
        rt.hooks.on_key_capture = Some(keys::capture);
        let mut ui = Self(rt);
        ui.settle();
        ui.run(Act::Go(screen));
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
    fn tasks(&mut self, act: crm_tasks::Do) {
        self.run(Act::Crm(CrmAct::Tasks(act)));
    }
    fn report(&mut self, act: crm_report::Do) {
        self.run(Act::Crm(CrmAct::Report(act)));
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
    fn whens(&self) -> Vec<When> {
        self.s().task_lines().iter().map(|l| l.when).collect()
    }
}

#[test]
fn the_tasks_stand_by_day_and_mine_come_first() {
    let mut ui = Ui::at(Screen::Tasks, 1440.0);
    let mine = ui.s().task_lines();
    assert!(ui.whens().is_sorted(), "{mine:?}");
    let who = |s: &State, id: &str| s.db.issue(id).unwrap().who.clone();
    assert!(mine.iter().filter(|l| !l.step).all(|l| who(ui.s(), &l.id) == "leo"));
    assert!(ui.has("tasks-Overdue") && ui.has(&mine[0].key));
    ui.keys("m");
    let all = ui.s().task_lines();
    assert!(all.len() > mine.len());
    assert!(all.iter().any(|l| !l.step && who(ui.s(), &l.id) == "mara"));
    // A contact with a next step stands among them, and leads to that contact.
    let step = all.iter().find(|l| l.step).unwrap().clone();
    let about = ui.s().task_about(&step);
    assert_eq!(about, [RecordId::new(CrmKind::Contact, &*step.id)]);
}

#[test]
fn a_task_is_typed_and_then_moved_and_finished_by_key() {
    let mut ui = Ui::at(Screen::Tasks, 1440.0);
    let name = ui.s().db.contacts[20].name.clone();
    ui.keys("n");
    ui.keys(&format!("Call {name} tomorrow 14:30"));
    let on = RecordId::new(CrmKind::Contact, &*ui.s().db.contacts[20].id);
    assert_eq!(ui.s().crm.tasks.whom, Whom::One(on.clone()));
    assert!(ui.has("task-about"));
    ui.key(Key::Enter);
    let line = ui.s().crm.tasks.cur.clone();
    let id = line.strip_prefix("task-").unwrap().to_string();
    let task = |ui: &Ui| ui.s().db.issue(&id).unwrap().clone();
    let is = task(&ui);
    assert_eq!((&*is.title, &*is.due_time), (&*format!("Call {name}"), "14:30"));
    assert_eq!((is.task, is.about), (Some(TaskKind::Call), vec![on]));
    let today = ui.s().db.timeline.today;
    assert_eq!(is.due.unwrap().day, today + 1);
    assert!(ui.s().crm.tasks.add.text.is_empty());
    // Out of the line, and then by key.
    ui.key(Key::Escape);
    ui.keys("1");
    assert_eq!(task(&ui).due.unwrap().day, today + 2);
    ui.keys("7");
    assert_eq!(task(&ui).due.unwrap().day, today + 9);
    ui.keys("e");
    assert_eq!(task(&ui).stored, Stored::Done);
    ui.keys("z");
    assert_eq!(task(&ui).stored, Stored::Todo);
}

/// The call, the finished task and the next one are one step, forth and back.
#[test]
fn working_through_writes_the_call_and_the_next_task_in_one_step() {
    let mut ui = Ui::at(Screen::Tasks, 1440.0);
    let before = ui.s().db.clone();
    ui.keys("w");
    let walk = |ui: &Ui| ui.s().crm.tasks.walk.clone().unwrap();
    let count = walk(&ui).all.len();
    assert!(count > 1);
    let first = walk(&ui).on().unwrap().clone();
    let id = first.strip_prefix("task-").unwrap().to_string();
    // The customer stands beside it.
    assert!(ui.has("record") && ui.has("walk-done"));
    let about = ui.s().db.issue(&id).unwrap().about.clone();
    ui.tasks(crm_tasks::Do::Outcome("no_answer"));
    ui.0.update(|s, _| {
        let w = s.crm.tasks.walk.as_mut().unwrap();
        w.next = TextEdit::new("tomorrow 10:00");
    });
    ui.tasks(crm_tasks::Do::Next(true));
    let s = ui.s();
    assert_eq!(s.db.issue(&id).unwrap().stored, Stored::Done);
    let note = s.db.notes.last().unwrap();
    assert_eq!((note.kind, &*note.outcome), (NoteKind::Call, "no_answer"));
    assert!(about.iter().all(|r| note.about.contains(r)));
    let next = s.db.issues.first().unwrap();
    // Only a day was typed, so it is the same call once more.
    assert_eq!(next.title, before.issue(&id).unwrap().title);
    assert_eq!((&*next.due_time, next.task), ("10:00", Some(TaskKind::Call)));
    assert_eq!((walk(&ui).at, walk(&ui).finished), (1, 1));
    ui.run(Act::Undo);
    let db = &ui.s().db;
    assert_eq!(db.issues.len(), before.issues.len());
    assert_eq!(db.notes.len(), before.notes.len());
    assert_eq!(db.issue(&id).unwrap().stored, Stored::Todo);
    // Skipping changes nothing, and after the last one it is over.
    while walk(&ui).on().is_some() {
        ui.keys("s");
    }
    assert!(ui.has("walk-back"));
    assert_eq!(ui.s().db.notes.len(), before.notes.len());
    ui.key(Key::Enter);
    assert!(ui.s().crm.tasks.walk.is_none() && ui.has("task-work"));
}

#[test]
fn a_window_without_room_leads_to_the_customer_instead() {
    let mut ui = Ui::at(Screen::Tasks, 700.0);
    ui.keys("w");
    assert!(ui.s().crm.peek.is_none() && ui.has("walk-done"));
}

#[test]
fn every_number_of_the_report_opens_its_deals() {
    let mut ui = Ui::at(Screen::Reports, 1440.0);
    for key in ["won", "open", "weighted", "created", "rate", "took"] {
        assert!(ui.has(&format!("figure-{key}")), "{key}");
    }
    assert!(ui.has("report-goal"));
    // Two currencies are never one sum.
    assert_eq!(ui.s().report_currencies(), ["EUR", "USD"]);
    let won = ui.s().report().unwrap().0.won.count as usize;
    ui.report(crm_report::Do::Behind(Pick::Won));
    assert_eq!(ui.s().report_behind(&Pick::Won).len(), won);
    assert!(ui.has("behind-0"));
    ui.key(Key::Down);
    assert_eq!(ui.s().crm.report.sel, 1);
    ui.key(Key::Enter);
    assert_eq!(ui.s().screen, Screen::Record);
    assert!(ui.s().ov.is_none());
}

#[test]
fn the_report_of_one_person_has_only_theirs() {
    let mut ui = Ui::at(Screen::Reports, 960.0);
    let all = ui.s().report().unwrap().0.clone();
    let mara = wire_id("mara");
    ui.report(crm_report::Do::Person(Some(mara)));
    let one = ui.s().report().unwrap().0.clone();
    assert!(one.won.count < all.won.count);
    assert!(one.people.iter().all(|p| p.person == Some(mara)));
    let theirs = all.people.iter().find(|p| p.person == Some(mara)).unwrap();
    assert_eq!(&one.people[0], theirs);
    ui.report(crm_report::Do::Behind(Pick::Person(Some(mara))));
    let open = Overlay::Crm(zack_app::state::crm::Sheet::Report(Sheet::Behind(
        Pick::Person(Some(mara)),
    )));
    assert_eq!(format!("{:?}", ui.s().ov.as_ref().unwrap()), format!("{open:?}"));
}
