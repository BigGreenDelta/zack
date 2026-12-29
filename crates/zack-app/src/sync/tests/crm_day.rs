//! What the settings of customers, the tasks and the reports send, read as the server reads it.
use super::*;
use crate::model::CrmKind;
use crate::state::crm::CrmAct;
use crate::state::crm_setup::{self, Doing, Tab};
use crate::state::{Screen, crm_tasks};
use zack_proto::{CrmReportInput, CrmSaveInput, FieldEdit, FieldType, PipelineEdit, StageAction};

const LINE: &str = "00000000-0000-4000-8000-0000000000e1";
const DEAL: &str = "00000000-0000-4000-8000-0000000000d1";
const FIRST: &str = "00000000-0000-4000-8000-0000000000f1";
const SECOND: &str = "00000000-0000-4000-8000-0000000000f2";

fn all() -> Vec<Row> {
    let stage = |n: u8, name: &str, kind: &str, chance: u8| {
        json!({"id": format!("00000000-0000-4000-8000-0000000000f{n}"), "name": name, "kind": kind,
            "probability": chance})
    };
    let stages = [
        stage(1, "First", "open", 20),
        stage(2, "Second", "open", 60),
        stage(3, "Won", "won", 100),
        stage(4, "Lost", "lost", 0),
    ];
    let line = json!({"name": "Shops", "position": 1.0, "stages": stages, "archived": false});
    let deal = json!({"name": "Terminals", "cents": 120_000, "currency": "EUR", "pipeline": LINE,
        "stage": SECOND, "position": 1.0, "stage_since": AT, "scope": "workspace", "creator": U1,
        "created": AT, "archived": false});
    vec![
        row("crm_pipeline", LINE, "1", line),
        row("deal", DEAL, "4", deal),
    ]
}

#[test]
fn what_is_set_up_and_typed_is_what_the_server_reads() {
    let (origin, fake) = serve();
    fake.lock().unwrap().more = all();
    let device = device_of_leo(&origin, &fake);
    let mut ui = window(&device);
    wait(&mut ui, "the deal", |s| s.db.deal(DEAL).is_some());
    let setup = |ui: &mut Window, act| {
        ui.update(|s, tx| {
            // Whatever the server sent since, Leo is an admin here.
            s.db.who.iter_mut().for_each(|w| w.admin = true);
            s.run(Act::Crm(CrmAct::Setup(act)), tx);
        });
    };
    let saved = |ui: &mut Window, fake: &Mutex<Fake>, n: usize| -> CrmSaveInput {
        let all = || -> Vec<CrmSaveInput> { sent(fake, "crm.save") };
        wait(ui, "the save", |s| s.queued == 0 && all().len() == n);
        let mut all = all();
        all.pop().unwrap()
    };
    ui.update(|s, tx| {
        s.run(Act::Go(Screen::CrmSetup), tx);
    });

    setup(&mut ui, crm_setup::Do::Of(CrmKind::Deal));
    setup(&mut ui, crm_setup::Do::Field(None));
    setup(&mut ui, crm_setup::Do::Type(FieldType::Choice));
    ui.update(|s, _| {
        s.crm.setup.field.name.text = "Till".into();
        s.crm.setup.option(0).text = "Tablet".into();
    });
    setup(&mut ui, crm_setup::Do::SaveField);
    let f: FieldEdit = saved(&mut ui, &fake, 1).field.unwrap();
    assert_eq!(
        (f.of, f.r#type),
        (Some(CrmKind::Deal), Some(FieldType::Choice))
    );
    assert_eq!((&*f.key.unwrap(), &*f.name.unwrap()), ("till", "Till"));
    assert_eq!(&*f.options.flatten().unwrap()[0].name, "Tablet");

    setup(&mut ui, crm_setup::Do::Show(Tab::Pipelines));
    setup(&mut ui, crm_setup::Do::Stage(None));
    setup(&mut ui, crm_setup::Do::AddAction(Doing::Task));
    ui.update(|s, _| {
        s.crm.setup.stage.name.text = "Trial".into();
        s.crm.setup.action(0, false).text = "Ask how it goes".into();
    });
    setup(&mut ui, crm_setup::Do::SaveStage);
    let p: PipelineEdit = saved(&mut ui, &fake, 2).pipeline.unwrap();
    assert!(p.moved.is_none() && p.name.is_none() && p.goals.is_none());
    let stages = p.stages.unwrap();
    let new = stages.iter().find(|x| *x.name == *"Trial").unwrap();
    assert!(matches!(
        new.on_enter.as_ref().unwrap()[0],
        StageAction::Task { .. }
    ));

    // A stage goes, and says where its deals are now.
    setup(&mut ui, crm_setup::Do::Stage(SECOND.parse().ok()));
    setup(&mut ui, crm_setup::Do::DropStage);
    setup(&mut ui, crm_setup::Do::To(FIRST.parse().unwrap()));
    setup(&mut ui, crm_setup::Do::MoveDeals);
    let p: PipelineEdit = saved(&mut ui, &fake, 3).pipeline.unwrap();
    assert_eq!(json!(p.moved), json!({ SECOND: FIRST }));
    assert!(!json!(p.stages).to_string().contains(SECOND));
    let moves: Vec<Value> = sent(&fake, "deal.save");
    assert!(moves.is_empty(), "the server moves them itself: {moves:?}");

    // A task that is typed is one issue with its kind, its day and its hour.
    ui.update(|s, tx| {
        s.run(Act::Go(Screen::Tasks), tx);
        s.crm.tasks.add.text = "Call the bakery tomorrow 14:30".into();
        for act in [crm_tasks::Do::Typed, crm_tasks::Do::Add] {
            s.run(Act::Crm(CrmAct::Tasks(act)), tx);
        }
    });
    let made = || -> Vec<zack_proto::dto::IssueCreateInput> { sent(&fake, "issue.create") };
    wait(&mut ui, "the task", |s| s.queued == 0 && !made().is_empty());
    let tasks = made();
    let task = json!(tasks[0].fields);
    assert_eq!(task["title"], "Call the bakery");
    assert_eq!(
        (&task["task"], &task["due_time"]),
        (&json!("call"), &json!("14:30"))
    );

    ui.update(|s, tx| s.run(Act::Go(Screen::Reports), tx));
    let asks = |f: &Mutex<Fake>| -> Vec<CrmReportInput> { sent(f, "crm.report") };
    wait(&mut ui, "the question", |_| !asks(&fake).is_empty());
    let asked = asks(&fake);
    assert!(asked[0].from.is_some() && asked[0].to.is_some());
}
