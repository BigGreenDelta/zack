//! The day of somebody who sells: what is to be done, the numbers of the team, and how it works.
use rune::{Env, Key, KeyEvent, Mods, Runtime, TextEdit};
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
use zack_app::state::crm_report::{self, Pick, Sheet};
use zack_app::state::crm_setup::{self, Tab};
use zack_app::state::crm_tasks::{self, By, Of, What, When, Whom};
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
    fn setup(&mut self, act: crm_setup::Do) {
        self.run(Act::Crm(CrmAct::Setup(act)));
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
    ui.0.update(|s, _| {
        let day = Some(s.db.timeline.date(s.db.timeline.today + 1));
        let c = std::sync::Arc::make_mut(&mut s.db.contacts[20]);
        (c.next_step, c.next_on, c.owner) = ("Send the offer".into(), day, "mara".into());
    });
    ui.settle();
    let mine = ui.s().task_lines();
    assert!(ui.whens().is_sorted(), "{mine:?}");
    let who = |s: &State, id: &str| s.db.issue(id).unwrap().who.clone();
    assert!(
        mine.iter()
            .filter(|l| l.what == What::Task)
            .all(|l| who(ui.s(), &l.id) == "leo")
    );
    assert!(ui.has("tasks-Overdue") && ui.has(&mine[0].key));
    ui.keys("m");
    let all = ui.s().task_lines();
    assert!(all.len() > mine.len());
    assert!(
        all.iter()
            .any(|l| l.what == What::Task && who(ui.s(), &l.id) == "mara")
    );
    // A contact with a next step stands among them, and leads to that contact.
    let step = all.iter().find(|l| l.what == What::Step).unwrap().clone();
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
    assert_eq!(
        (&*is.title, &*is.due_time),
        (&*format!("Call {name}"), "14:30")
    );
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
    assert_eq!(
        (&*next.due_time, next.task),
        ("10:00", Some(TaskKind::Call))
    );
    assert_eq!((walk(&ui).at, walk(&ui).finished), (1, 1));
    ui.run(Act::Undo { sure: true });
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
    assert_eq!(
        format!("{:?}", ui.s().ov.as_ref().unwrap()),
        format!("{open:?}")
    );
}

#[test]
fn by_customer_the_next_appointment_comes_first() {
    let mut ui = Ui::at(Screen::Tasks, 1440.0);
    ui.tasks(crm_tasks::Do::Everybody(true));
    let open = |s: &State| {
        let all = s.task_lines().into_iter();
        all.filter(|l| l.when != When::Done).count()
    };
    ui.tasks(crm_tasks::Do::By(By::Customer));
    let blocks = ui.s().task_blocks();
    // Every open line is in one block, and nothing that is finished.
    assert_eq!(
        blocks.iter().map(|b| b.lines.len()).sum::<usize>(),
        open(ui.s())
    );
    let named = blocks.iter().filter(|b| b.of != Of::Customer(None));
    let first: Vec<_> = named.map(|b| b.lines[0].day).collect();
    let days: Vec<_> = first.iter().flatten().collect();
    assert!(days.is_sorted() && first[..days.len()].iter().all(Option::is_some));
    let firm = blocks.iter().find_map(|b| match &b.of {
        Of::Customer(Some(r)) if r.kind == CrmKind::Company => Some(r.clone()),
        _ => None,
    });
    let firm = firm.unwrap();
    assert!(ui.has(&format!("tasks-of-{}", firm.id)));
    // The head says how far they are: the stage of an open deal of that company.
    if let Some(stage) = ui.s().task_stage(&firm) {
        let db = &ui.s().db;
        let deals = db.deals_of(&firm.id);
        assert!(
            deals
                .iter()
                .any(|d| *db.deal_stage(d).unwrap().name == *stage)
        );
    }
}

#[test]
fn by_month_the_open_deals_without_a_day_stand_below() {
    let mut ui = Ui::at(Screen::Tasks, 1440.0);
    ui.tasks(crm_tasks::Do::Everybody(true));
    ui.tasks(crm_tasks::Do::By(By::Month));
    let blocks = ui.s().task_blocks();
    let months = blocks.iter().filter_map(|b| match b.of {
        Of::Month(day) => Some(day),
        _ => None,
    });
    let months: Vec<_> = months.collect();
    assert!(!months.is_empty() && months.is_sorted());
    let deals = blocks.last().unwrap();
    assert_eq!(deals.of, Of::Deals);
    let place = |s: &State, id: &str| {
        let d = s.db.deal(id).unwrap();
        let stages = &s.db.pipeline(&d.pipeline).unwrap().stages;
        stages.iter().position(|x| x.id == d.stage).unwrap()
    };
    let far: Vec<_> = deals.lines.iter().map(|l| place(ui.s(), &l.id)).collect();
    assert!(far.is_sorted_by(|a, b| a >= b), "{far:?}");
    // With a task that has a day, the deal is planned and leaves the list.
    let first = deals.lines[0].clone();
    let name = ui.s().db.deal(&first.id).unwrap().name.clone();
    ui.keys("n");
    ui.keys(&format!("Call {name} tomorrow"));
    ui.key(Key::Enter);
    let blocks = ui.s().task_blocks();
    let there = |l: &crm_tasks::Line| l.id == first.id;
    assert!(!blocks.iter().flat_map(|b| &b.lines).any(there));
}

// ── Settings ───────────────────────────────────────────────────────────────

fn field<'a>(s: &'a State, name: &str) -> &'a zack_proto::Field {
    s.db.fields.iter().find(|f| *f.name == *name).unwrap()
}
#[test]
fn a_field_is_made_moved_and_switched_off() {
    let mut ui = Ui::at(Screen::CrmSetup, 1440.0);
    let count = ui.s().db.fields.len();
    ui.setup(crm_setup::Do::Field(None));
    assert!(ui.s().crm.setup.field.name.focused);
    // Without a name it says so and stays open.
    ui.key(Key::Enter);
    assert!(ui.has("setup-wrong") && ui.s().db.fields.len() == count);
    ui.keys("Größe der Kasse");
    ui.setup(crm_setup::Do::Type(zack_proto::FieldType::Choice));
    ui.0.update(|s, _| {
        s.crm.setup.option(0).text = "Klein".into();
        s.crm.setup.option(1).text = "Groß".into();
    });
    ui.setup(crm_setup::Do::Required);
    ui.key(Key::Enter);
    assert!(ui.s().ov.is_none(), "{:?}", ui.s().crm.setup.field.wrong);
    let f = field(ui.s(), "Größe der Kasse").clone();
    assert_eq!(
        (f.of, &*f.key, f.required),
        (CrmKind::Contact, "groesse_der_kasse", Some(true))
    );
    let keys: Vec<String> = f
        .options
        .iter()
        .flatten()
        .map(|o| o.key.to_string())
        .collect();
    assert_eq!(keys, ["klein", "gross"]);

    // A new name keeps the keys, so nothing that is filled in gets lost.
    let id = f.id.to_string();
    ui.setup(crm_setup::Do::Field(Some(id.clone())));
    ui.0.update(|s, _| s.crm.setup.option(1).text = "Riesig".into());
    ui.setup(crm_setup::Do::SaveField);
    let options = field(ui.s(), "Größe der Kasse").options.clone().unwrap();
    assert_eq!((&*options[1].key, &*options[1].name), ("gross", "Riesig"));

    // It stands last. By key it goes up, and dropped on the first one it is the first.
    let order = |ui: &Ui| crm_setup::order(ui.s());
    let own = format!("field-{id}");
    assert_eq!(order(&ui).last(), Some(&own));
    let first = order(&ui)[0].clone();
    if first != own {
        ui.setup(crm_setup::Do::Drop(own.clone(), first));
        assert_eq!(order(&ui)[0], own);
    }
    ui.setup(crm_setup::Do::OffField(id.clone(), true));
    assert!(!order(&ui).contains(&own) && ui.has(&format!("off-{id}")));
    ui.run(Act::Undo { sure: true });
    assert!(order(&ui).contains(&own));
}

#[test]
fn a_stage_with_deals_asks_where_they_go() {
    let mut ui = Ui::at(Screen::CrmSetup, 1440.0);
    ui.setup(crm_setup::Do::Show(Tab::Pipelines));
    let stages = |s: &State| s.setup_pipeline().unwrap().stages.clone();
    let before = stages(ui.s());
    let open = |x: &&zack_proto::DealStage| x.kind == zack_proto::StageKind::Open;
    let with = |s: &State, id: Id| s.db.deals.iter().filter(|d| d.stage == id).count();
    let gone = before
        .iter()
        .filter(open)
        .find(|x| with(ui.s(), x.id) > 0)
        .unwrap()
        .clone();
    let count = with(ui.s(), gone.id);
    ui.setup(crm_setup::Do::Stage(Some(gone.id)));
    ui.setup(crm_setup::Do::DropStage);
    // It is still there, and a stage of the same kind is offered.
    assert_eq!(stages(ui.s()), before);
    let home = ui.s().crm.setup.stage.to.unwrap();
    assert!(before.iter().filter(open).any(|x| x.id == home));
    assert!(ui.has(&format!("home-{home}")));
    let was = with(ui.s(), home);
    ui.key(Key::Enter);
    assert!(!stages(ui.s()).iter().any(|x| x.id == gone.id));
    assert_eq!(
        (with(ui.s(), gone.id), with(ui.s(), home)),
        (0, was + count)
    );
    // One step back brings both.
    ui.run(Act::Undo { sure: true });
    assert_eq!(stages(ui.s()), before);
    assert_eq!((with(ui.s(), gone.id), with(ui.s(), home)), (count, was));
    // The one for won deals has to stay.
    let won = before
        .iter()
        .find(|x| x.kind == zack_proto::StageKind::Won)
        .unwrap();
    ui.setup(crm_setup::Do::Stage(Some(won.id)));
    ui.setup(crm_setup::Do::DropStage);
    assert!(ui.has("setup-wrong") && stages(ui.s()) == before);
}

#[test]
fn a_stage_says_what_it_asks_for_and_what_it_does() {
    let mut ui = Ui::at(Screen::CrmSetup, 1440.0);
    ui.setup(crm_setup::Do::Show(Tab::Pipelines));
    ui.setup(crm_setup::Do::Stage(None));
    ui.keys("Trial");
    ui.setup(crm_setup::Do::Need("amount".into()));
    ui.key(Key::Escape);
    ui.0.update(|s, _| s.crm.setup.stage.percent.text = "140".into());
    ui.setup(crm_setup::Do::AddAction(crm_setup::Doing::Task));
    ui.setup(crm_setup::Do::SaveStage);
    assert!(ui.has("setup-wrong"));
    ui.0.update(|s, _| {
        s.crm.setup.stage.percent.text = "40".into();
        s.crm.setup.stage.days.text = "10".into();
        s.crm.setup.action(0, false).text = "Ask how it goes".into();
        s.crm.setup.action(0, true).text = "3".into();
    });
    ui.setup(crm_setup::Do::SaveStage);
    let all = ui.s().setup_pipeline().unwrap().stages.clone();
    let at = all.iter().position(|x| *x.name == *"Trial").unwrap();
    let made = &all[at];
    assert_eq!((made.probability, made.stale_days), (40, Some(10)));
    assert_eq!(&*made.needs.as_ref().unwrap()[0], "amount");
    let does = &made.on_enter.as_ref().unwrap()[0];
    let zack_proto::StageAction::Task {
        title, days, to, ..
    } = does
    else {
        panic!("{does:?}")
    };
    assert_eq!((&**title, *days, *to), ("Ask how it goes", 3, None));
    // An open one stands before those where a deal ends, and goes up by key.
    assert_eq!(all[at + 1].kind, zack_proto::StageKind::Won);
    ui.0.update(|s, _| s.crm.setup.cur = format!("stage-{}", made.id));
    let mods = Mods {
        alt: true,
        ..Mods::default()
    };
    ui.0.key(KeyEvent { key: Key::Up, mods });
    ui.settle();
    assert_eq!(ui.s().setup_pipeline().unwrap().stages[at - 1].id, made.id);
}

/// However much is in it, and however low the window: what a dialog is for stays in sight.
#[test]
fn a_long_dialog_keeps_its_buttons() {
    use crm_setup::{Do, Doing};
    let mut ui = Ui::at(Screen::CrmSetup, 390.0);
    ui.setup(Do::Show(Tab::Pipelines));
    ui.setup(Do::Stage(None));
    (0..6).for_each(|_| ui.setup(Do::AddAction(Doing::Task)));
    let (_, y) = ui.0.find("setup-save").unwrap();
    // It starts at 14 % of the height and takes at most 72 % of it.
    assert!((700.0..774.0).contains(&y), "{y}");
}

#[test]
fn goals_and_the_name_are_saved_when_somebody_leaves_them() {
    let mut ui = Ui::at(Screen::CrmSetup, 1440.0);
    ui.setup(crm_setup::Do::Show(Tab::Pipelines));
    let mara = wire_id("mara");
    ui.0.update(|s, _| {
        s.crm.setup.name.text = "Shops".into();
        s.crm.setup.goal(mara).text = "12.500".into();
    });
    ui.setup(crm_setup::Do::Show(Tab::General));
    let p = ui.s().setup_pipeline().unwrap();
    assert_eq!(p.name, "Shops");
    let goal = p.goals.iter().flatten().find(|g| g.person == mara).unwrap();
    assert_eq!(goal.money.cents, 1_250_000);

    ui.setup(crm_setup::Do::Currency("CHF".into()));
    assert_eq!(ui.s().db.currency(), "CHF");
    let was = crm_setup::by_mail(ui.s());
    ui.setup(crm_setup::Do::ByMail);
    assert_eq!(crm_setup::by_mail(ui.s()), !was);
}

#[test]
fn whoever_is_no_admin_sees_it_and_changes_nothing() {
    let mut ui = Ui::at(Screen::CrmSetup, 1440.0);
    ui.0.update(|s, _| s.db.who.iter_mut().for_each(|w| w.admin = false));
    ui.settle();
    assert!(ui.has("setup-note") && !ui.has("field-new"));
    let before = ui.s().db.clone();
    ui.setup(crm_setup::Do::Show(Tab::Pipelines));
    assert!(!ui.has("stage-new") && !ui.has("pipeline-name"));
    ui.setup(crm_setup::Do::Stage(None));
    ui.setup(crm_setup::Do::NewPipeline);
    ui.setup(crm_setup::Do::ByMail);
    assert!(ui.s().ov.is_none());
    assert_eq!(ui.s().db.pipelines.len(), before.pipelines.len());
}

#[test]
fn the_settings_lead_there_and_back() {
    use zack_app::state::settings::{Do as Set, Page};
    let mut ui = Ui::at(Screen::Settings, 960.0);
    ui.run(Act::Go(Screen::CrmSetup));
    assert!(ui.has("crm-setup"));
    ui.run(Act::Settings(Set::Show(Page::Team)));
    assert_eq!(
        (ui.s().screen, ui.s().settings.page),
        (Screen::Settings, Page::Team)
    );
}
/// The page is the last one of the strip, so a narrow window has to move there.
#[test]
fn a_narrow_window_shows_which_page_of_the_settings_is_open() {
    let mut ui = Ui::at(Screen::Inbox, 390.0);
    ui.run(Act::Go(Screen::CrmSetup));
    let (x, _) = ui.0.find("tab-on").unwrap();
    assert!((60.0..390.0).contains(&x), "{x}");
}
