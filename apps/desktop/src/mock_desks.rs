//! What the desks show in the demo: a hand-over between two agents that waits for you, a question,
//! a colleague your task blocks, and agents at work. Every name and project here is invented.
//! Only `--mock` adds it, so tests that count the demo's cards keep their numbers.

use super::Mock;
use crate::api::*;
use crate::i18n::messages as m;
use crate::requests::Request;
use chrono::{TimeDelta, Utc};
use serde_json::json;

fn ago(minutes: i64) -> String {
    (Utc::now() - TimeDelta::minutes(minutes)).to_rfc3339()
}

fn agent(handle: &str, owner: &str) -> Actor {
    Actor {
        id: handle.into(),
        handle: handle.into(),
        name: handle.into(),
        kind: "agent".into(),
        owner_id: Some(owner.into()),
        role: "member".into(),
        ..Actor::default()
    }
}

fn task(num: u32, title: &str, who: &str, kind: &str, project: &str, minutes: i64) -> Task {
    Task {
        id: num.to_string(),
        num,
        title: title.into(),
        status: Status::Doing,
        assignee_id: Some(who.into()),
        assignee: Some(who.into()),
        assignee_kind: Some(kind.into()),
        creator_id: Some("toni".into()),
        creator: Some("toni".into()),
        creator_kind: Some("human".into()),
        project_id: Some(project.into()),
        project: Some(project.into()),
        weight: Some("easy".into()),
        updated_at: Some(ago(minutes)),
        ..Task::default()
    }
}

fn ask(id: &str, from: &str, num: u32, minutes: i64, me: &str, value: serde_json::Value) -> InboxItem {
    let mut request: Request = serde_json::from_value(value).unwrap_or_default();
    request.id = id.into();
    request.from = Some(from.into());
    request.task = Some(num);
    request.owner_id = me.into();
    request.created_at = ago(minutes);
    request.deadline = (Utc::now() + TimeDelta::hours(20)).to_rfc3339();
    InboxItem {
        id: format!("in-{id}"),
        kind: InboxKind::Request,
        from: Some(from.into()),
        from_kind: Some("agent".into()),
        created_at: Some(ago(minutes)),
        request: Some(Box::new(request)),
        ..InboxItem::default()
    }
}

pub fn seed(mock: &mut Mock) {
    let me = mock.data.me.id.clone();
    for (handle, owner) in [("scout-toni", me.as_str()), ("codex-toni", me.as_str()), ("lektor-toni", me.as_str()), ("codex-mara", "mara")] {
        mock.data.actors.push(agent(handle, owner));
    }
    mock.data.tasks.extend([
        task(31, m::desktop_shell_demo_measure(), "scout-toni", "agent", "glutbogen", 9),
        task(32, m::desktop_shell_demo_import(), "codex-toni", "agent", "glutbogen", 40),
        task(33, m::desktop_shell_demo_labels(), "lektor-toni", "agent", "tonregal", 15),
        task(34, m::desktop_shell_demo_photos(), "codex-mara", "agent", "flockentakt", 22),
    ]);
    // Jonas cannot go on before Toni has written the hand-over.
    if let Some(task) = mock.data.tasks.iter_mut().find(|task| task.num == 44) {
        task.blocked_by = vec![51];
        task.updated_at = Some(ago(70));
    }
    if let Some(task) = mock.data.tasks.iter_mut().find(|task| task.num == 47) {
        task.updated_at = Some(ago(3));
    }
    let handover = ask("d1", "scout-toni", 31, 6, &me, json!({
        "state": "pending",
        "to": "codex-toni",
        "asksYou": true,
        "question": {
            "question": m::desktop_shell_demo_handover(),
            "activity": m::desktop_shell_demo_handover_why(),
            "blocker": "",
            "options": []
        },
        "handoff": { "form": "task", "evidenceNeeded": m::desktop_shell_demo_handover_proof() }
    }));
    let question = ask("d2", "lektor-toni", 33, 18, &me, json!({
        "state": "pending",
        "asksYou": true,
        "question": {
            "question": m::desktop_shell_demo_question(),
            "activity": m::desktop_shell_demo_question_meanwhile(),
            "blocker": "",
            "options": [m::desktop_shell_demo_short(), m::desktop_shell_demo_long()],
            "recommended": m::desktop_shell_demo_short(),
            "reason": m::desktop_shell_demo_question_why()
        }
    }));
    mock.data.inbox.extend([handover, question]);
}

/// Worst case: three times the agents, names that do not end, sixty drafts.
pub fn crowd(mock: &mut Mock) {
    let me = mock.data.me.id.clone();
    for number in 1..=11u32 {
        let handle = if number % 4 == 0 { format!("dokumentations-und-uebersetzungs-agent-{number}") } else { format!("agent-{number}") };
        mock.data.actors.push(agent(&handle, &me));
        let title = m::desktop_shell_demo_endless(number);
        mock.data.tasks.push(task(100 + number, &title, &handle, "agent", "glutbogen", i64::from(number) * 3));
        if number % 3 == 0 {
            mock.data.inbox.push(ask(&format!("c{number}"), &handle, 100 + number, i64::from(number), &me, json!({
                "state": "pending", "asksYou": true,
                "question": { "question": title, "options": [m::desktop_shell_demo_short(), m::desktop_shell_demo_long()], "recommended": m::desktop_shell_demo_long() }
            })));
        }
    }
    if let Some(actor) = mock.data.actors.iter_mut().find(|actor| actor.handle == "mara") {
        actor.name = "Mara-Friederike Lindqvist von der Hohenwarte".into(); // i18n-ignore: fictional names
    }
    for number in 1..=60u32 {
        let mut draft = task(200 + number, &m::desktop_shell_demo_endless(number), "toni", "human", "tonregal", i64::from(number));
        draft.status = Status::Draft;
        mock.data.tasks.push(draft);
    }
}

/// Nobody waits: the work goes on without you.
pub fn calm(mock: &mut Mock) {
    mock.data.inbox.clear();
    for task in &mut mock.data.tasks {
        task.blocked_by.clear();
    }
}
