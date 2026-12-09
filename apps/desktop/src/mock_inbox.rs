//! A made-up team for the Inbox scenes: what agents ask, what a colleague and a colleague's
//! agent put on your plate, and what your agents noted for themselves. Every name, company and
//! address here is invented.

use super::Mock;
use crate::api::*;
use crate::requests::Request;
use chrono::{TimeDelta, Utc};
use serde_json::json;

fn ago(minutes: i64) -> String {
    (Utc::now() - TimeDelta::minutes(minutes)).to_rfc3339()
}

fn hence(hours: i64) -> String {
    (Utc::now() + TimeDelta::hours(hours)).to_rfc3339()
}

/// Replace the demo with the made-up team. Your own id stays the mock's, so every other
/// mock operation keeps working.
pub fn fragen(mock: &mut Mock) {
    let me_id = mock.data.me.id.clone();
    let person = |id: &str, name: &str| Actor {
        id: id.into(),
        handle: id.into(),
        name: name.into(),
        kind: "human".into(),
        role: "member".into(),
        ..Actor::default()
    };
    let agent = |id: &str, owner: &str| Actor {
        id: id.into(),
        handle: id.into(),
        name: id.into(),
        kind: "agent".into(),
        owner_id: Some(owner.into()),
        role: "member".into(),
        ..Actor::default()
    };
    let mut me = person(&me_id, "Robin Albrecht");
    me.handle = "robin".into();
    me.role = "owner".into();
    mock.data.me = me.clone();
    mock.data.actors = vec![
        me,
        person("mara", "Mara Lindqvist"),
        person("jonas", "Jonas Weber"),
        agent("claude-robin", &me_id),
        agent("scout-robin", &me_id),
        agent("codex-mara", "mara"),
    ];
    let project = |slug: &str, name: &str, tier: &str| Project {
        id: slug.into(),
        slug: slug.into(),
        name: name.into(),
        tier: Some(tier.into()),
        ..Project::default()
    };
    mock.data.projects = vec![
        project("werkstatt", "Werkstatt", "firma"),
        project("lichtpunkt", "Lichtpunkt", "produkt"),
        project("hafenblick", "Hafenblick", "beratung"),
    ];
    let actors = mock.data.actors.clone();
    let kind_of = |id: &str| actors.iter().find(|a| a.id == id).map(|a| a.kind.clone());
    let task = |num: u32, title: &str, body: &str, status: Status, creator: &str, assignee: Option<&str>, project: &str| Task {
        id: format!("f{num}"),
        num,
        title: title.into(),
        body: Some(body.into()),
        preview: Some(body.chars().take(140).collect()),
        status,
        creator_id: Some(creator.into()),
        creator: Some(creator.into()),
        creator_kind: kind_of(creator),
        assignee_id: assignee.map(Into::into),
        assignee: assignee.map(|a| if a == me_id { "robin".into() } else { a.into() }),
        assignee_kind: assignee.and_then(kind_of),
        project_id: Some(project.into()),
        project: Some(project.into()),
        updated_at: Some(ago(30)),
        ..Task::default()
    };
    let mine = Some(me_id.as_str());
    let mut tasks = vec![
        task(71, "Startseite für Lichtpunkt neu aufbauen", "Die Startseite bekommt ein neues Raster. Die Navigation ist fertig, das Raster hängt an einer Entscheidung.", Status::Doing, &me_id, Some("claude-robin"), "lichtpunkt"),
        task(72, "Angebot Lichtpunkt 2027 an Hafenblick", "Das Angebot ist fertig formuliert und wartet nur noch auf den Versand.", Status::Doing, &me_id, Some("claude-robin"), "hafenblick"),
        task(74, "Texte für den Hafenblick-Workshop gegenlesen", "Drei Seiten Einladung und Ablauf. Mir geht es vor allem um den Ton im zweiten Absatz.", Status::Todo, "mara", mine, "hafenblick"),
        task(75, "Messdaten aus dem Pilot auswerten", "Die Rohdaten liegen im Projektordner. Eine Seite Zusammenfassung reicht.", Status::Draft, "codex-mara", mine, "lichtpunkt"),
        task(76, "Fix", "siehe oben", Status::Draft, "claude-robin", mine, "lichtpunkt"),
        task(77, "Navigation der Startseite umbauen", "Für Z-71: Menüpunkte zusammenlegen.", Status::Draft, "claude-robin", None, "lichtpunkt"),
        task(78, "Bildgrößen für Lichtpunkt prüfen", "Für Z-71: alle Bilder unter 200 KB.", Status::Draft, "claude-robin", None, "lichtpunkt"),
        task(79, "Notizen aus dem Hafenblick-Gespräch ordnen", "Für das Angebot: was zugesagt wurde.", Status::Draft, "claude-robin", None, "hafenblick"),
        task(80, "Testkonto für Lantern Chat anlegen", "Für den Abgleich der Nachrichten.", Status::Draft, "scout-robin", Some("claude-robin"), "werkstatt"),
    ];
    // A harvest: two drafts claude-robin pulled from a workshop transcript, naming nobody.
    for (num, title) in [(81, "Raumplan für den Workshop festlegen"), (82, "Teilnehmerliste an Hafenblick schicken")] {
        let mut draft = task(num, title, "Aus dem Gespräch vom Montag.", Status::Draft, "claude-robin", None, "hafenblick");
        draft.source_id = Some("transkript-workshop".into());
        tasks.push(draft);
    }
    let request = |id: &str, from: &str, task: Option<u32>, created: String, value: serde_json::Value| {
        let mut request: Request = serde_json::from_value(value).unwrap_or_default();
        request.id = id.into();
        request.from = Some(from.into());
        request.task = task;
        request.owner_id = me_id.clone();
        request.created_at = created;
        if request.deadline.is_empty() {
            request.deadline = hence(26);
        }
        request
    };
    let item = |id: &str, kind: InboxKind, task: Option<&Task>, from: &str, created: String| InboxItem {
        id: id.into(),
        kind,
        task: task.cloned(),
        comment_id: None,
        from: Some(from.into()),
        from_kind: kind_of(from),
        comment: None,
        patch: None,
        created_at: Some(created),
        also: Vec::new(),
        request: None,
        title: None,
        time_week_id: None,
        week: None,
        week_actor: None,
        week_note: None,
        time_entry_id: None,
        ..Default::default()
    };
    let find = |num: u32| tasks.iter().find(|t| t.num == num);
    let mut asked = item("in-r1", InboxKind::Request, None, "claude-robin", ago(12));
    asked.request = Some(Box::new(request("r1", "claude-robin", Some(71), ago(12), json!({
        "state": "pending",
        "deadline": hence(5),
        "question": {
            "question": "Welche Variante der Startseite soll ich bauen?",
            "activity": "Ich baue die Navigation weiter, die bleibt in beiden Varianten gleich.",
            "blocker": "Das Raster der Startseite hängt an dieser Entscheidung.",
            "options": ["Schmal, eine Spalte", "Breit mit Seitenleiste", "Beide als Entwurf"],
            "recommended": "Breit mit Seitenleiste",
            "reason": "Die Seitenleiste zeigt die nächsten Termine ohne Klick.",
            "fallback": "Ich baue die breite Variante."
        }
    }))));
    asked.task = find(71).cloned();
    let mut approval = item("in-r2", InboxKind::Request, None, "claude-robin", ago(40));
    approval.request = Some(Box::new(request("r2", "claude-robin", Some(72), ago(40), json!({
        "state": "pending",
        "deadline": hence(20),
        "question": { "question": "Angebot an Hafenblick senden", "activity": "Warte auf deine Freigabe.", "fallback": "Ich führe den Schritt nicht aus." },
        "approval": { "fingerprint": "demo", "payload": {
            "kind": "send-external",
            "target": "Angebot Lichtpunkt 2027 an Hafenblick senden",
            "values": [
                { "name": "Empfänger", "value": "einkauf@hafenblick.example" },
                { "name": "Betreff", "value": "Angebot Lichtpunkt 2027" },
                { "name": "Betrag (Cent)", "value": 1290000 },
                { "name": "Anhang (SHA-256)", "value": "9f2c…41ab" }
            ]
        }}
    }))));
    approval.task = find(72).cloned();
    let mut takeover = item("in-r3", InboxKind::Request, None, "scout-robin", ago(55));
    takeover.request = Some(Box::new(request("r3", "scout-robin", None, ago(55), json!({
        "state": "pending",
        "question": { "question": "Bitte melde dich im Testkonto von Lantern Chat an.", "activity": "Bitte übernimm kurz.", "blocker": "Browserfenster »Lantern Admin«, Schritt 2 von 3", "fallback": "Ich warte mit diesem Schritt." },
        "action": { "where": "Browserfenster »Lantern Admin«, Schritt 2 von 3" }
    }))));
    let mut secret = item("in-r4", InboxKind::Request, None, "scout-robin", ago(70));
    secret.request = Some(Box::new(request("r4", "scout-robin", None, ago(70), json!({
        "state": "pending",
        "deadline": hence(30),
        "question": {
            "question": "Ich brauche den API-Schlüssel der Lantern-Testumgebung.",
            "activity": "Ich richte solange den Abgleich ohne Versand ein.",
            "blocker": "Ohne Schlüssel kann ich keine Testnachricht schicken.",
            "options": [], "recommended": "",
            "reason": "Den Schlüssel gibt es nur in der Admin-Oberfläche.",
            "fallback": "Ich teste nur mit Beispieldaten."
        }
    }))));
    let mut slot = item("in-r5", InboxKind::Request, None, "scout-robin", ago(25));
    slot.request = Some(Box::new(request("r5", "scout-robin", None, ago(25), json!({
        "state": "pending",
        "deadline": hence(40),
        "question": {
            "question": "Zugang für den Lantern-Testversand",
            "activity": "Ich bereite den Versand vor.",
            "blocker": "Wartet auf einen passenden Agent.",
            "options": []
        },
        "handoff": { "form": "credential", "slot": "lantern-test", "evidenceNeeded": "Der Testversand läuft durch." }
    }))));
    let inbox = vec![
        item("in-74", InboxKind::Assigned, find(74), "mara", ago(90)),
        asked,
        approval,
        takeover,
        secret,
        item("in-75", InboxKind::Draft, find(75), "codex-mara", ago(30)),
        item("in-76", InboxKind::Draft, find(76), "claude-robin", ago(20)),
        item("in-77", InboxKind::Draft, find(77), "claude-robin", ago(8)),
        item("in-78", InboxKind::Draft, find(78), "claude-robin", ago(7)),
        item("in-79", InboxKind::Draft, find(79), "claude-robin", ago(6)),
        item("in-80", InboxKind::Draft, find(80), "scout-robin", ago(5)),
        slot,
        item("in-81", InboxKind::Draft, find(81), "claude-robin", ago(4)),
        item("in-82", InboxKind::Draft, find(82), "claude-robin", ago(4)),
        {
            let mut mention = item("in-m1", InboxKind::Mention, find(74), "jonas", ago(15));
            mention.comment = Some("@robin der zweite Absatz ist von mir, frag gern nach.".into());
            mention
        },
    ];
    mock.data.tasks = tasks;
    mock.data.done = Vec::new();
    mock.data.inbox = inbox;
    mock.comments.clear();
    mock.comments.insert(
        "f71".into(),
        vec![Comment {
            id: Some("fc-1".into()),
            kind: Some("comment".into()),
            author_id: Some("claude-robin".into()),
            author: Some("claude-robin".into()),
            actor_kind: Some("agent".into()),
            body: "Navigation steht. Für das Raster brauche ich noch die Entscheidung.".into(),
            patch: None,
            created_at: Some(ago(14)),
            resolved_at: None,
        }],
    );
}
