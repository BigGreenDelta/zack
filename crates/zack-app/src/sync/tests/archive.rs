//! What is archived leaves the lists, waits in one place and comes back.
use super::*;
use crate::table::Row as _;

fn queued(queue: &[Pending]) -> Vec<Arc<Row>> {
    overlay(
        rows().into_iter().map(Arc::new).collect(),
        queue,
        DaysOf::default(),
    )
}
fn state() -> State {
    let db = project(rows(), today(), Some(U1.parse().unwrap()));
    State::new(db, crate::theme::Theme::Dark, crate::theme::Accent::Steel)
}

#[test]
fn a_write_on_its_way_archives_and_brings_back() {
    let say = |op: &str, id: &str, input: Value| {
        let mut input = input;
        (input["id"], input["expected"]) = (json!(id), json!("1"));
        Pending {
            key: op.into(),
            op: op.into(),
            input,
            base_rev: "1".into(),
        }
    };
    let shown = |queue: &[Pending]| {
        let db = project(queued(queue), today(), Some(U1.parse().unwrap()));
        let ids: Vec<String> = db.archived.iter().map(|a| a.id().into()).collect();
        (db.issues.len(), db.projects.len(), ids)
    };
    let (issues, projects, none) = shown(&[]);
    assert!(none.is_empty());
    let away = say("issue.update", I1, json!({"patch": {"archived": true}}));
    let back = say("issue.update", I1, json!({"patch": {"archived": false}}));
    let one = std::slice::from_ref(&away);
    assert_eq!(shown(one), (issues - 1, projects, vec![I1.into()]));
    assert_eq!(shown(&[away.clone(), back]), (issues, projects, vec![]));
    let away = say("project.save", P1, json!({"archived": true}));
    let both = [one[0].clone(), away.clone()];
    let mut s = State::new(
        project(queued(&both), today(), None),
        crate::theme::Theme::Dark,
        crate::theme::Accent::Steel,
    );
    s.apply(Act::Go(crate::state::Screen::Projects));
    s.apply(Act::ProjectTab(crate::state::PTab::Archive));
    let env = rune::Env::new(true, 1.0);
    let mut ui = rune::Runtime::new(s, crate::views::view, (1440.0, 900.0), env);
    ui.frame(0.0);
    assert!(ui.find(&format!("back-{P1}")).is_some());
    assert!(
        ui.find(&format!("back-{I1}")).is_none(),
        "it waits for its project"
    );
    let (left, projects_left, ids) = shown(&[away]);
    assert_eq!((projects_left, ids), (projects - 1, vec![P1.to_string()]));
    assert_eq!(left, issues - 2, "its issues go along");
}

#[test]
fn archive_and_bring_back_on_screen() {
    let mut s = state();
    let before = s.db.clone();
    s.apply(Act::Open("Z-42".into()));
    s.apply(Act::Archive(I1.into()));
    assert!(s.db.issue("Z-42").is_none() && s.open.is_none());
    assert_eq!(s.db.archived[0].name(), "Verify webhooks");
    s.apply(Act::OpenProject("checkout".into()));
    s.apply(Act::ArchiveProject(P1.into()));
    assert!(s.db.project("checkout").is_none() && s.proj.is_none());
    s.apply(Act::BringBack(P1.into()));
    s.apply(Act::BringBack(I1.into()));
    assert!(s.db.archived.is_empty());
    assert_eq!(s.db.projects, before.projects);
    assert_eq!(s.db.issues.len(), before.issues.len());
    s.undo(false);
    assert_eq!(s.db.archived.len(), 1);
}

#[test]
fn an_archived_project_takes_its_cycle_along() {
    let mut rows = rows();
    let cycle = json!({"id": I9, "rev": "1", "project": P1, "name": "May", "start": "2026-12-01", "end": "2027-01-31"});
    rows.push(row("cycle", I9, "1", cycle));
    assert!(project(rows.clone(), today(), None).cycle.is_some());
    let shut = rows.iter_mut().find(|r| r.id == P1).unwrap();
    shut.data["archived"] = json!(true);
    assert!(project(rows, today(), None).cycle.is_none());
}
