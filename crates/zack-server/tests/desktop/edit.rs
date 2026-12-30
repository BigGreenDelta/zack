//! What a person edits in the window: projects, milestones, cycles, properties and history, against
//! the real server and its database.
use super::contacts::{Window, until, window};
use super::*;
use chrono::{Days, Local, NaiveDate};
use rune::TextEdit;
use zack_app::model::{CrmKind, Filter, RecordId};
use zack_app::state::lists::{self, By};
use zack_app::state::plan::{Do, End, Part, Said, Sheet, Tier};
use zack_app::state::{Act, Overlay, Screen, State, props};
use zack_app::theme::Bead;

fn plan(ui: &mut Window, act: Do) {
    ui.state.apply(Act::Plan(act));
}
/// Opens a form, types into it and presses Enter.
fn fill(ui: &mut Window, act: Do, text: &str) {
    plan(ui, act);
    ui.state.plan.text.text = text.into();
    let Some(Overlay::Plan(sheet)) = &ui.state.ov else {
        panic!("no form for {text}")
    };
    let said = ui.state.said(sheet);
    assert!(!matches!(said, Said::No(_)), "{text}: {said:?}");
    plan(ui, Do::Save);
}
async fn project(stack: &Stack, name: &str, tier: &str) -> Id {
    let id = Id::new_v4();
    let input = json!({"id": id, "expected": "0", "name": name, "slug": name, "tier": tier,
        "health": "unknown", "archived": false});
    stack.op("project.save", input).await;
    id
}
/// Until the database has exactly one row like this.
async fn stored(stack: &Stack, ui: &mut Window, what: &str, sql: &str) {
    let sql = format!("SELECT count(*) FROM {sql}");
    until(ui, what, async |_| stack.count(&sql).await == 1).await;
}

#[tokio::test]
async fn every_edit_of_a_project_is_kept() {
    let stack = Stack::new().await;
    let home = Temp::new();
    let mut ui = window(&stack, &home).await;
    let today = Local::now().date_naive();
    let day = |n: u64| today + Days::new(n);

    until(&mut ui, "sign-in", async |s| !s.db.me.is_empty()).await;
    // Made here, and changed twice before the server has answered once.
    ui.state.apply(Act::NewProject);
    ui.state.draft.title.text = "Bäckerei".into();
    ui.state.apply(Act::CreateProject);
    let id = ui.state.proj.clone().unwrap();
    plan(&mut ui, Do::Name(id.clone()));
    ui.state.plan.words.text = "Bakery".into();
    plan(&mut ui, Do::Goal(id.clone()));
    ui.state.plan.words.text = "Bread at seven.".into();
    ui.state.commit_inspector();
    fill(&mut ui, Do::Day(id.clone(), End::Start), "today");
    let target = day(30).to_string();
    fill(&mut ui, Do::Day(id.clone(), End::Target), &target);
    let all = format!(
        "projects WHERE workspace_id=$1 AND name='Bakery' \
         AND goal='Bread at seven.' AND start_date='{today}' AND target_date='{target}' \
         AND lead_id IS NOT NULL AND tier='firma'"
    );
    stored(&stack, &mut ui, "all edits", &all).await;
    // The page stays open, whatever its short name is by now.
    let open = ui
        .state
        .proj
        .as_deref()
        .and_then(|p| ui.state.db.project(p));
    let open = open.and_then(|p| p.remote.as_ref());
    assert_eq!(open.map(|r| r.id.as_str()), Some(id.as_str()), "still open");

    // What can be set can be taken away.
    plan(&mut ui, Do::Lead(id.clone(), String::new()));
    plan(&mut ui, Do::Day(id.clone(), End::Target));
    plan(&mut ui, Do::NoDay);
    plan(&mut ui, Do::Goal(id.clone()));
    ui.state.plan.words.text.clear();
    ui.state.commit_inspector();
    let none = "projects WHERE workspace_id=$1 AND name='Bakery' AND goal IS NULL \
         AND lead_id IS NULL AND target_date IS NULL AND start_date IS NOT NULL";
    stored(&stack, &mut ui, "nothing left", none).await;
    ui.state.apply(Act::Undo { sure: true });
    let goal = "projects WHERE workspace_id=$1 AND goal='Bread at seven.' AND lead_id IS NULL";
    stored(&stack, &mut ui, "the goal again", goal).await;

    plan(&mut ui, Do::Color(id, Bead::Rose));
    let color = "projects WHERE workspace_id=$1 AND name='Bakery' AND color='rose'";
    stored(&stack, &mut ui, "the colour", color).await;
}

#[tokio::test]
async fn milestones_and_cycles_reach_the_server() {
    let stack = Stack::new().await;
    let home = Temp::new();
    project(&stack, "shop", "produkt").await;
    let mut ui = window(&stack, &home).await;
    let ready = async |s: &State| s.db.project("shop").is_some();
    until(&mut ui, "the project", ready).await;
    let today = Local::now().date_naive();
    let in_ten = today + Days::new(10);

    let new = format!("Beta {in_ten}");
    fill(&mut ui, Do::NewMilestone("shop".into()), &new);
    let m = ui.state.db.project("shop").unwrap().ms[0].id.clone();
    fill(
        &mut ui,
        Do::EditMilestone(m.clone(), Part::Name),
        "Public beta",
    );
    let sql =
        format!("milestones WHERE workspace_id=$1 AND name='Public beta' AND due_on='{in_ten}'");
    stored(&stack, &mut ui, "the milestone", &sql).await;
    plan(&mut ui, Do::EditMilestone(m.clone(), Part::Day));
    plan(&mut ui, Do::NoDay);
    let sql = "milestones WHERE workspace_id=$1 AND name='Public beta' AND due_on IS NULL";
    stored(&stack, &mut ui, "no day", sql).await;

    // The proposal as it is: two weeks for everybody, then the next two for the project.
    plan(&mut ui, Do::NewCycle(String::new()));
    let Some(Overlay::Plan(sheet)) = ui.state.ov.clone() else {
        panic!("no form")
    };
    let Said::Span(name, a, b) = ui.state.said(&sheet) else {
        panic!("no days")
    };
    assert_eq!((name.as_str(), b), ("Cycle 1", a + Days::new(13)));
    plan(&mut ui, Do::Save);
    let sql = format!(
        "cycles WHERE workspace_id=$1 AND project_id IS NULL AND name='Cycle 1' \
         AND start_date='{a}' AND end_date='{b}'"
    );
    stored(&stack, &mut ui, "the cycle", &sql).await;
    plan(&mut ui, Do::NewCycle("shop".into()));
    plan(&mut ui, Do::Own(false));
    let Some(Overlay::Plan(Sheet::NewCycle { own: false, .. })) = &ui.state.ov else {
        panic!("it belongs to the workspace now")
    };
    plan(&mut ui, Do::Own(true));
    plan(&mut ui, Do::Save);
    let sql = "cycles c JOIN projects p ON p.id=c.project_id \
         WHERE c.workspace_id=$1 AND p.slug='shop' AND c.name='Cycle 1'";
    stored(&stack, &mut ui, "the project's own", sql).await;

    let own = |s: &State| {
        let shop = &s.db.project("shop").unwrap().id;
        s.db.cycles.iter().find(|c| c.project == *shop).cloned()
    };
    let c = own(&ui.state).unwrap().id;
    fill(&mut ui, Do::EditCycle(c.clone(), Part::Name), "Sprint");
    let (a, b) = (today - Days::new(3), today + Days::new(4));
    fill(&mut ui, Do::EditCycle(c, Part::Day), &format!("{a} to {b}"));
    let sql = format!(
        "cycles WHERE workspace_id=$1 AND name='Sprint' AND start_date='{a}' AND end_date='{b}' \
         AND project_id IS NOT NULL"
    );
    stored(&stack, &mut ui, "new days", &sql).await;

    // Closed is gone from the window and kept on the server, and one undo brings it back.
    let c = own(&ui.state).unwrap().id;
    let closed = |table: &str, name: &str| {
        format!("{table} WHERE workspace_id=$1 AND name='{name}' AND archived_at IS NOT NULL")
    };
    for (act, table, name) in [
        (Do::ArchiveCycle(c.clone()), "cycles", "Sprint"),
        (Do::ArchiveMilestone(m.clone()), "milestones", "Public beta"),
    ] {
        until(&mut ui, "all sent", async |s| s.queued == 0).await;
        plan(&mut ui, act);
        stored(&stack, &mut ui, "closed", &closed(table, name)).await;
        until(&mut ui, "the receipt", async |s| {
            s.queued == 0 && (s.cycle(&c).is_none() || s.milestone(&m).is_none())
        })
        .await;
        ui.state.apply(Act::Undo { sure: true });
        let open = closed(table, name).replace("NOT NULL", "NULL");
        stored(&stack, &mut ui, "open again", &open).await;
        until(&mut ui, "here again", async |s| {
            s.cycle(&c).is_some() && s.milestone(&m).is_some()
        })
        .await;
    }
}

/// A name that is saved because the next thing is pressed. The window has not heard of the first save
/// when it sends the second one.
#[tokio::test]
async fn two_edits_in_one_moment_are_both_kept() {
    let stack = Stack::new().await;
    let home = Temp::new();
    project(&stack, "shop", "produkt").await;
    let mut ui = window(&stack, &home).await;
    let ready = async |s: &State| s.queued == 0 && s.db.project("shop").is_some();
    until(&mut ui, "the project", ready).await;
    let id = ui.state.db.project("shop").unwrap().id.clone();
    plan(&mut ui, Do::NewCycle("shop".into()));
    plan(&mut ui, Do::Save);
    until(&mut ui, "the cycle", async |s| {
        s.queued == 0 && s.db.cycles.iter().any(|c| c.remote.is_some())
    })
    .await;

    plan(&mut ui, Do::Name(id.clone()));
    ui.state.plan.words.text = "Bakery".into();
    ui.state.commit_inspector();
    plan(&mut ui, Do::Color(id, Bead::Rose));
    let c = ui.state.db.cycles[0].id.clone();
    fill(&mut ui, Do::EditCycle(c.clone(), Part::Name), "Sprint");
    let today = Local::now().date_naive();
    let (a, b) = (today - Days::new(3), today + Days::new(4));
    fill(&mut ui, Do::EditCycle(c, Part::Day), &format!("{a} to {b}"));

    until(&mut ui, "all sent", async |s| s.queued == 0).await;
    let sql = "projects WHERE workspace_id=$1 AND name='Bakery' AND color='rose'";
    stored(&stack, &mut ui, "name and colour", sql).await;
    let sql = format!(
        "cycles WHERE workspace_id=$1 AND name='Sprint' AND start_date='{a}' AND end_date='{b}'"
    );
    stored(&stack, &mut ui, "name and days", &sql).await;
}

/// One names the project anew while the other writes its goal. Neither has seen the other's.
#[tokio::test]
async fn two_people_edit_one_project_at_once() {
    let stack = Stack::new().await;
    let homes = [Temp::new(), Temp::new()];
    project(&stack, "shop", "produkt").await;
    let mut a = window(&stack, &homes[0]).await;
    let mut b = window(&stack, &homes[1]).await;
    let here = async |s: &State| s.db.project("shop").is_some();
    until(&mut a, "the project", here).await;
    until(&mut b, "the project", here).await;

    plan(&mut a, Do::Name("shop".into()));
    a.state.plan.words.text = "Storefront".into();
    plan(&mut b, Do::Goal("shop".into()));
    b.state.plan.words.text = "Sell a chair.".into();
    a.state.commit_inspector();
    b.state.commit_inspector();
    let both = async |s: &State| {
        let p = s.db.project("shop").unwrap();
        p.name == "Storefront" && p.goal == "Sell a chair."
    };
    until(&mut a, "both in the first window", both).await;
    until(&mut b, "both in the second window", both).await;
    let sql = "projects WHERE workspace_id=$1 AND slug='shop' AND name='Storefront' \
         AND goal='Sell a chair.'";
    stored(&stack, &mut a, "both on the server", sql).await;
}

/// Somebody else renames the project while its name is being typed here. Theirs is not lost without a
/// word. What they change next to the typed field is nothing to ask about.
#[tokio::test]
async fn a_name_that_changed_while_typing_is_asked_about() {
    let stack = Stack::new().await;
    let home = Temp::new();
    let shop = project(&stack, "shop", "produkt").await;
    let mut ui = window(&stack, &home).await;
    until(&mut ui, "the project", async |s| {
        s.db.project("shop").is_some()
    })
    .await;
    let theirs = async |rev: &str, name: &str| {
        let input = json!({"id": shop, "expected": rev, "name": name, "slug": "shop",
            "tier": "produkt", "health": "unknown", "archived": false});
        stack.op("project.save", input).await;
    };
    let named = |s: &State, name: &str| s.db.project("shop").unwrap().name == name;

    plan(&mut ui, Do::Name("shop".into()));
    ui.state.plan.words.text = "Storefront".into();
    theirs("1", "Market").await;
    until(&mut ui, "their name", async |s| named(s, "Market")).await;
    ui.state.commit_inspector();
    until(
        &mut ui,
        "the question",
        async |s| matches!(&s.ov, Some(Overlay::Conflict(p)) if p.input["name"] == "Storefront"),
    )
    .await;
    let sql = "projects WHERE workspace_id=$1 AND name='Market'";
    stored(&stack, &mut ui, "theirs until somebody decides", sql).await;
    let Some(Overlay::Conflict(p)) = &ui.state.ov else {
        panic!("no question")
    };
    let mine = Act::Retry(p.key.clone());
    ui.state.apply(mine);
    let sql = "projects WHERE workspace_id=$1 AND name='Storefront' AND rev=3";
    stored(&stack, &mut ui, "mine", sql).await;
    until(&mut ui, "all sent", async |s| {
        s.queued == 0 && named(s, "Storefront")
    })
    .await;

    plan(&mut ui, Do::Goal("shop".into()));
    ui.state.plan.words.text = "Sell a chair.".into();
    theirs("3", "Fair").await;
    until(&mut ui, "their next name", async |s| named(s, "Fair")).await;
    ui.state.commit_inspector();
    let sql = "projects WHERE workspace_id=$1 AND name='Fair' AND goal='Sell a chair.'";
    stored(&stack, &mut ui, "both", sql).await;
    assert!(ui.state.ov.is_none());
}

#[tokio::test]
async fn a_product_becomes_a_company_and_one_undo_brings_it_back() {
    let stack = Stack::new().await;
    let home = Temp::new();
    let shop = project(&stack, "shop", "produkt").await;
    for side in ["sales", "produkt"] {
        let fields = json!({"title": side, "project": shop, "side": side});
        let input = json!({"id": Id::new_v4(), "mode": "commit", "fields": fields});
        stack.op("issue.create", input).await;
    }
    let mut ui = window(&stack, &home).await;
    let ready = async |s: &State| s.sided("shop").len() == 2;
    until(&mut ui, "both sides", ready).await;

    plan(&mut ui, Do::Kind("shop".into(), Tier::Company));
    assert!(matches!(
        &ui.state.ov,
        Some(Overlay::Plan(Sheet::Sides { .. }))
    ));
    plan(&mut ui, Do::Save);
    let sql = "projects p WHERE p.workspace_id=$1 AND p.tier='firma' AND \
         (SELECT count(*) FROM issues i WHERE i.project_id=p.id AND i.side IS NULL)=2";
    stored(&stack, &mut ui, "a company", sql).await;
    // Give the last receipt time to arrive, so the Undo is one on the server.
    let ready = async |s: &State| s.queued == 0 && s.db.project("shop").unwrap().tier == "firma";
    until(&mut ui, "the receipt", ready).await;

    ui.state.apply(Act::Undo { sure: true });
    let sql = "projects p WHERE p.workspace_id=$1 AND p.tier='produkt' AND \
         (SELECT count(DISTINCT i.side) FROM issues i WHERE i.project_id=p.id)=2";
    stored(&stack, &mut ui, "a product again", sql).await;
    until(&mut ui, "both sides here", async |s| {
        s.sided("shop").len() == 2
    })
    .await;
}

/// Three issues at once, a sub-issue in place, and a line of the history that is taken back.
#[tokio::test]
async fn properties_and_history_of_issues_reach_the_server() {
    let stack = Stack::new().await;
    let home = Temp::new();
    let shop = project(&stack, "shop", "firma").await;
    let launch = Id::new_v4();
    let input = json!({"id": launch, "expected": "0", "project": shop, "name": "Launch"});
    stack.op("milestone.save", input).await;
    for title in ["One", "Two", "Three"] {
        let fields = json!({"title": title, "project": shop});
        let input = json!({"id": Id::new_v4(), "mode": "commit", "fields": fields});
        stack.op("issue.create", input).await;
    }
    let mut ui = window(&stack, &home).await;
    until(&mut ui, "three issues", async |s| {
        s.db.issues.len() == 3 && !s.db.me.is_empty()
    })
    .await;
    let all: Vec<String> = ["Z-1", "Z-2", "Z-3"].map(String::from).into();
    let count = async |what: &str| {
        let sql = format!("SELECT count(*) FROM issues i WHERE workspace_id=$1 AND {what}");
        stack.count(&sql).await
    };
    let day = NaiveDate::from_ymd_opt(2027, 1, 4);
    for (what, act) in [
        (
            "milestone_id IS NOT NULL",
            props::Do::Milestone(all.clone(), launch.to_string()),
        ),
        (
            "planned_on='2027-01-04'",
            props::Do::Planned(all.clone(), day),
        ),
        ("scope='private'", props::Do::Private(all.clone(), true)),
        (
            "EXISTS(SELECT 1 FROM issue_labels l WHERE l.issue_id=i.id)",
            props::Do::NewLabel(all.clone(), "ops".into()),
        ),
    ] {
        ui.state.apply(Act::Props(act));
        until(&mut ui, what, async |s| {
            s.queued == 0 && count(what).await == 3
        })
        .await;
    }
    ui.state.props.sub.text = "Below".into();
    ui.state.apply(Act::Props(props::Do::AddSub("Z-1".into())));
    let below = "parent_id IS NOT NULL AND title='Below' AND scope='private'";
    until(&mut ui, below, async |s| {
        s.queued == 0 && count(below).await == 1
    })
    .await;

    ui.state.apply(Act::Open("Z-2".into()));
    let found = |s: &State| {
        let mut all = s.past.events.iter().filter(|e| e.undoable);
        let on = |e: &&zack_proto::Event| e.changes.iter().any(|c| c.field == "planned_on");
        all.find(on).map(|e| e.id)
    };
    until(&mut ui, "the history", async |s| found(s).is_some()).await;
    let event = found(&ui.state).unwrap();
    ui.state.apply(Act::UndoEvent(event));
    until(&mut ui, "one day taken back", async |_| {
        count("planned_on IS NULL AND title='Two'").await == 1
            && count("planned_on IS NOT NULL").await == 2
    })
    .await;
    until(&mut ui, "the line struck through", async |s| {
        s.past.events.iter().any(|e| e.inverse_of == Some(event))
    })
    .await;
}

/// A private sub-issue below a shared issue, and the template of it. No version of any shared page has
/// its title, so there is nothing that somebody else could read.
#[tokio::test]
async fn a_shared_template_names_nothing_private() {
    let stack = Stack::new().await;
    let home = Temp::new();
    let above = stack.issue("Launch").await;
    for (title, scope) in [("Tell the press", "workspace"), ("Let Bo go", "private")] {
        let fields = json!({"title": title, "parent": above["id"], "scope": scope});
        let input = json!({"id": Id::new_v4(), "mode": "commit", "fields": fields});
        stack.op("issue.create", input).await;
    }
    let mut ui = window(&stack, &home).await;
    let both = async |s: &State| s.db.issue("Z-1").is_some_and(|i| i.subs.len() == 2);
    until(&mut ui, "both sub-issues", both).await;
    let save = zack_app::state::templates::Do::SaveIssue("Z-1".into());
    ui.state.apply(Act::Template(save));
    let there = "page_versions WHERE workspace_id=$1 AND title='Launch' \
         AND slug LIKE 'templates/issues/%' AND markdown LIKE '%Tell the press%'";
    stored(&stack, &mut ui, "the template", there).await;
    let told =
        "SELECT count(*) FROM page_versions WHERE workspace_id=$1 AND markdown LIKE '%Let Bo%'";
    assert_eq!(stack.count(told).await, 0);
}

/// One line of the history is taken back. The step before it can still be undone, and the line stays
/// taken back.
#[tokio::test]
async fn an_undo_in_the_history_leaves_the_step_before_it_whole() {
    let stack = Stack::new().await;
    let home = Temp::new();
    for title in ["One", "Two"] {
        stack.issue(title).await;
    }
    let mut ui = window(&stack, &home).await;
    until(&mut ui, "two issues", async |s| {
        s.db.issues.len() == 2 && !s.db.me.is_empty()
    })
    .await;
    let all: Vec<String> = ["Z-1", "Z-2"].map(String::from).into();
    let day = NaiveDate::from_ymd_opt(2027, 1, 4);
    let planned = props::Do::Planned(vec!["Z-1".into()], day);
    ui.state.apply(Act::Props(planned));
    ui.state.apply(Act::Priority(all, 4));
    ui.state.apply(Act::Open("Z-1".into()));
    let found = |s: &State| {
        let mut all = s.past.events.iter().filter(|e| e.undoable);
        let on = |e: &&zack_proto::Event| e.changes.iter().any(|c| c.field == "planned_on");
        all.find(on).map(|e| e.id)
    };
    until(&mut ui, "the history", async |s| {
        s.queued == 0 && found(s).is_some()
    })
    .await;
    let event = found(&ui.state).unwrap();
    ui.state.apply(Act::UndoEvent(event));
    let sql = "issues WHERE workspace_id=$1 AND title='One' AND planned_on IS NULL \
         AND priority='urgent'";
    stored(&stack, &mut ui, "the day taken back", sql).await;
    until(&mut ui, "the receipt", async |s| s.queued == 0).await;
    ui.state.apply(Act::Undo { sure: true });
    until(&mut ui, "both as they were", async |_| {
        let sql = "SELECT count(*) FROM issues WHERE workspace_id=$1 AND priority='none' \
             AND planned_on IS NULL";
        stack.count(sql).await == 2
    })
    .await;
}

/// The title changed twice, so the first change cannot be taken back alone. Its line does not say
/// that it was.
#[tokio::test]
async fn a_refused_undo_leaves_its_line_as_it_was() {
    let stack = Stack::new().await;
    let home = Temp::new();
    let issue = stack.issue("First").await;
    for (rev, title) in [("1", "Second"), ("2", "Third")] {
        let input = json!({"id": issue["id"], "expected": rev, "patch": {"title": title}});
        stack.op("issue.update", input).await;
    }
    let mut ui = window(&stack, &home).await;
    until(&mut ui, "the issue", async |s| s.db.issue("Z-1").is_some()).await;
    ui.state.apply(Act::Open("Z-1".into()));
    let found = |s: &State| {
        let mut all = s.past.events.iter();
        let on = |e: &&zack_proto::Event| {
            let second = |c: &zack_proto::Change| c.after == Some(json!("Second"));
            e.op == "issue.update" && e.changes.iter().any(second)
        };
        all.find(on).map(|e| e.id)
    };
    until(&mut ui, "the history", async |s| found(s).is_some()).await;
    let event = found(&ui.state).unwrap();
    // Three changes of one person at once are one line until somebody unfolds it.
    let first = ui.state.past.events[0].id;
    ui.state.apply(Act::FoldPast(first));
    ui.state.apply(Act::UndoEvent(event));
    assert_eq!(shown(&ui.state, event), Some((false, false)), "on its way");
    until(&mut ui, "the refusal", async |s| {
        shown(s, event) == Some((false, true))
    })
    .await;
    let toast = ui.state.toast.as_ref().map(|t| t.text.clone());
    assert!(toast.is_some_and(|t| t.contains("undo")), "it says why");
    let sql = "issues WHERE workspace_id=$1 AND title='Third'";
    stored(&stack, &mut ui, "the title of now", sql).await;
}
/// Whether the line of this change is struck through, and whether it has an undo.
fn shown(s: &State, event: Id) -> Option<(bool, bool)> {
    let lines = s.past_lines(&[]).into_iter();
    let mut lines = lines.filter(|l| l.key == event.to_string() && l.fold.is_none());
    lines.next().map(|l| (l.undone, l.undo.is_some()))
}

/// A customer of an issue, set without a connection, made by its name, and changed while somebody
/// else changes the same issue.
#[tokio::test]
async fn the_customer_of_an_issue_is_a_property_like_its_project() {
    let stack = Stack::new().await;
    let homes = [Temp::new(), Temp::new()];
    // The first question about customers makes the stages.
    stack.op("crm.setup", json!({})).await;
    let firm = Id::new_v4();
    let input = json!({"id": firm, "expected": "0", "name": "Flowers"});
    stack.op("company.save", input).await;
    let shop = project(&stack, "shop", "firma").await;
    for title in ["One", "Two"] {
        let fields = json!({"title": title});
        let input = json!({"id": Id::new_v4(), "mode": "commit", "fields": fields});
        stack.op("issue.create", input).await;
    }
    let mut a = window(&stack, &homes[0]).await;
    let mut b = window(&stack, &homes[1]).await;
    let here = async |s: &State| {
        s.db.issues.len() == 2 && s.has_crm() && s.db.companies.len() == 1 && !s.db.me.is_empty()
    };
    until(&mut a, "all of it", here).await;
    until(&mut b, "all of it", here).await;
    let name = |s: &State, id: &str| -> Option<String> {
        s.customer_name(s.db.issue(id)?).map(str::to_owned)
    };
    let set = |id: &str, to: Option<Id>| {
        let to = to.map(|id| RecordId::new(CrmKind::Company, id.to_string()));
        Act::Props(props::Do::Customer(vec![id.into()], to))
    };

    // The customer in one window and the project in the other, in the same moment.
    a.state.apply(set("Z-1", Some(firm)));
    let project = b.state.db.project("shop").unwrap().id.clone();
    b.state.apply(Act::Move(vec!["Z-1".into()], project));
    let sql = format!(
        "issues WHERE workspace_id=$1 AND number=1 AND about_companies='{{{firm}}}' AND project_id='{shop}'"
    );
    stored(&stack, &mut a, "both", &sql).await;
    until(&mut b, "the name in the other window", async |s| {
        name(s, "Z-1").as_deref() == Some("Flowers")
    })
    .await;

    // A new one by its name: the firm, its place in the first stage, and the issue.
    let new = props::Do::NewCustomer(vec!["Z-2".into()], "Books".into());
    a.state.apply(Act::Props(new));
    assert_eq!(name(&a.state, "Z-2").as_deref(), Some("Books"));
    let sql = "issues i JOIN companies c ON c.id=ANY(i.about_companies) WHERE i.workspace_id=$1 \
         AND number=2 AND c.name='Books' AND EXISTS(SELECT FROM deals d WHERE c.id=ANY(d.companies))";
    stored(&stack, &mut a, "the new customer", sql).await;
    until(&mut b, "it in the other window", async |s| {
        name(s, "Z-2").as_deref() == Some("Books")
    })
    .await;
    until(&mut a, "all sent", async |s| s.queued == 0).await;
    a.state.apply(set("Z-2", None));
    let sql = "issues WHERE workspace_id=$1 AND number=2 AND about_companies='{}'";
    stored(&stack, &mut a, "taken away", sql).await;
    until(&mut a, "all sent", async |s| s.queued == 0).await;
    a.state.apply(Act::Undo { sure: false });
    let sql = "issues WHERE workspace_id=$1 AND number=2 AND about_companies<>'{}'";
    stored(&stack, &mut a, "and back with one undo", sql).await;

    // A view that asks for it reads the same in the other window.
    let filter = Filter {
        customers: vec![firm.to_string()],
        ..Filter::default()
    };
    a.state.apply(Act::Go(Screen::Issues));
    a.state.apply(Act::SetFilter(filter.clone().into()));
    a.state.apply(Act::GroupBy(By::Customer));
    a.state.apply(lists::Do::Form(None).into());
    a.state.lists.form.name = TextEdit::new("Flowers");
    a.state.apply(lists::Do::Named.into());
    until(&mut b, "the view", async |s| {
        let mut all = s.db.views.iter();
        all.any(|v| v.name == "Flowers" && v.filter == filter && v.shape.group == By::Customer)
    })
    .await;
}
