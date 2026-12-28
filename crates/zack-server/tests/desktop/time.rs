//! The time of a person from two windows of theirs, against the real server and its database.
use super::contacts::{Window, until, window};
use super::*;
use zack_app::state::{
    Act, State,
    time::{Spot, TimeAct},
};

const RUNNING: &str =
    "SELECT count(*) FROM time_entries WHERE workspace_id=$1 AND ended_at IS NULL";
const ALL: &str = "SELECT count(*) FROM time_entries WHERE workspace_id=$1 AND archived_at IS NULL";

fn id(s: &State, title: &str) -> String {
    let issue = s.db.issues.iter().find(|i| i.title == title);
    issue.unwrap().id.clone()
}
fn act(ui: &mut Window, act: TimeAct) {
    ui.state.apply(Act::Time(act));
}

#[tokio::test]
async fn two_windows_of_one_person_have_one_timer() {
    let stack = Stack::new().await;
    stack.issue("First").await;
    stack.issue("Second").await;
    let (one, two) = (Temp::new(), Temp::new());
    let (mut one, mut two) = (window(&stack, &one).await, window(&stack, &two).await);
    for ui in [&mut one, &mut two] {
        until(ui, "both issues", async |s| {
            s.db.issues.len() == 2 && !s.db.me.is_empty()
        })
        .await;
    }
    let (first, second) = (id(&one.state, "First"), id(&one.state, "Second"));
    act(&mut one, TimeAct::Toggle(Some(first.clone())));
    until(&mut two, "the timer of the other window", async |s| {
        s.runs_on(&first)
    })
    .await;
    act(&mut two, TimeAct::Toggle(Some(second.clone())));
    until(&mut one, "the next timer", async |s| s.runs_on(&second)).await;
    assert_eq!(stack.count(RUNNING).await, 1);
    // Whichever window stops it.
    act(&mut one, TimeAct::Stop(None));
    until(&mut two, "no timer", async |s| s.running().is_none()).await;
    until(&mut one, "nothing runs", async |_| {
        stack.count(RUNNING).await == 0
    })
    .await;
    assert_eq!(stack.count(ALL).await, 2);
}

#[tokio::test]
async fn what_a_person_types_about_time_arrives() {
    let stack = Stack::new().await;
    let project = json!({"id": Id::new_v4(), "expected": "0", "name": "Fair", "slug": "fair",
        "tier": "firma", "health": "unknown", "archived": false});
    stack.op("project.save", project).await;
    stack.issue("First").await;
    let home = Temp::new();
    let mut ui = window(&stack, &home).await;
    until(&mut ui, "the project", async |s| {
        s.db.project("fair").is_some() && !s.db.issues.is_empty() && !s.db.me.is_empty()
    })
    .await;
    assert!(ui.state.db.is_admin(), "the owner has everybody's time");
    let first = id(&ui.state, "First");
    macro_rules! saved {
        ($what:expr, $sql:expr, $n:expr) => {
            until(&mut ui, $what, async |_| stack.count($sql).await == $n).await
        };
    }

    // What the project is worth.
    act(&mut ui, TimeAct::Paid("fair".into(), true));
    saved!(
        "billable",
        "SELECT count(*) FROM time_projects WHERE workspace_id=$1 AND billable",
        1
    );
    until(&mut ui, "its revision", async |s| {
        s.db.worth("fair").rev == "1"
    })
    .await;
    ui.state.time.rate.text = "90,50".into();
    ui.state.time.budget.text = "2".into();
    act(&mut ui, TimeAct::SaveWorth("fair".into()));
    saved!(
        "rate and budget",
        "SELECT count(*) FROM time_projects WHERE workspace_id=$1 AND rate_cents=9050 AND budget_minutes=120",
        1
    );

    // Words become an entry with the rate of its project, and other words change it.
    ui.state.time.add.text = "9-10:30 yesterday #fair Booth".into();
    act(&mut ui, TimeAct::Add);
    saved!(
        "the entry",
        "SELECT count(*) FROM time_entries WHERE workspace_id=$1 AND note='Booth' AND billable \
         AND rate_cents=9050 AND ended_at-started_at='90 minutes'",
        1
    );
    let entry = ui.state.db.work[0].id.clone();
    until(&mut ui, "its revision", async |s| s.db.work[0].rev == "1").await;
    let day = ui.state.db.work[0].day;
    act(&mut ui, TimeAct::Day(day));
    act(&mut ui, TimeAct::Fix(entry.clone()));
    ui.state.time.words.text = "9-11 #fair Booth and talks".into();
    act(&mut ui, TimeAct::SaveFix);
    saved!(
        "the change",
        "SELECT count(*) FROM time_entries WHERE workspace_id=$1 AND note='Booth and talks' \
         AND ended_at-started_at='2 hours'",
        1
    );

    // A cell of the week.
    let column = ui.state.time_week().iter().position(|d| *d == day);
    let spot = Spot {
        who: ui.state.db.me.clone(),
        project: String::new(),
        issue: first,
    };
    act(&mut ui, TimeAct::Cell(spot, column.unwrap()));
    ui.state.time.amount.text = "0:45".into();
    act(&mut ui, TimeAct::SaveCell);
    saved!(
        "the cell",
        "SELECT count(*) FROM time_entries t JOIN issues i ON i.id=t.issue_id WHERE t.workspace_id=$1 \
         AND i.title='First' AND t.ended_at-t.started_at='45 minutes'",
        1
    );

    // Gone and back.
    until(&mut ui, "both rows", async |s| {
        s.db.work.iter().all(|w| w.rev != "0")
    })
    .await;
    act(&mut ui, TimeAct::Remove(entry));
    saved!("removed", ALL, 1);
    ui.state.apply(Act::Undo { sure: true });
    saved!("back", ALL, 2);

    // The report of another program, twice.
    let report = home.0.join("report.csv");
    let lines = "Project,Description,User,Billable,Start Date,Start Time,End Date,End Time\n\
        Fair,Setup,,Yes,14/12/2026,09:00,14/12/2026,10:30\nElsewhere,Talk,,No,15/12/2026,11:00,15/12/2026,12:00\n";
    fs::write(&report, lines).unwrap();
    for _ in 0..2 {
        ui.state.take_table(&report);
        let found = ui.state.time.brought.clone().expect("a table");
        assert!(found.text.starts_with("2 entries") && found.more.contains("Elsewhere"));
        act(&mut ui, TimeAct::Bring);
        saved!(
            "the import",
            "SELECT count(*) FROM time_entries WHERE workspace_id=$1 AND external_ref IS NOT NULL",
            2
        );
    }
    until(&mut ui, "all of it here", async |s| s.db.work.len() == 4).await;
    assert_eq!(stack.count(ALL).await, 4);
}
