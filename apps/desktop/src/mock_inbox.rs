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
        task(77, "Navigation der Startseite umbauen", "Für Z-71: Menüpunkte zusammenlegen.", Status::Draft, "claude-robin", Some("claude-robin"), "lichtpunkt"),
        task(78, "Bildgrößen für Lichtpunkt prüfen", "Für Z-71: alle Bilder unter 200 KB.", Status::Draft, "claude-robin", Some("claude-robin"), "lichtpunkt"),
        task(79, "Notizen aus dem Hafenblick-Gespräch ordnen", "Für das Angebot: was zugesagt wurde.", Status::Draft, "claude-robin", Some("claude-robin"), "hafenblick"),
        task(80, "Testkonto für Lantern Chat anlegen", "Für den Abgleich der Nachrichten.", Status::Draft, "scout-robin", Some("claude-robin"), "werkstatt"),
    ];
    // A harvest: two drafts claude-robin pulled from a workshop transcript. Robin's own agent
    // proposes them, so they wait for nobody: one line under Notiert (`ownAgentDraft`).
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

/// Tonight's case, made up: one agent proposed 25 and then 20 drafts in two goes, a second
/// agent three, a third one single draft; two questions, a key request and the day's wiki
/// digest wait. Under Notiert: the agent's own notes, a task its own agent put on the list,
/// an ended key grant and a withdrawn question. The pile is eight cards, not 54 rows.
pub fn stapel(mock: &mut Mock) {
    fragen(mock);
    let me_id = mock.data.me.id.clone();
    mock.data.actors.push(Actor {
        id: "lotse-jonas".into(),
        handle: "lotse-jonas".into(),
        name: "lotse-jonas".into(),
        kind: "agent".into(),
        owner_id: Some("jonas".into()),
        role: "member".into(),
        ..Actor::default()
    });
    let actors = mock.data.actors.clone();
    let kind_of = |id: &str| actors.iter().find(|a| a.id == id).map(|a| a.kind.clone());
    let draft = |num: u32, title: String, creator: &str, assignee: &str| Task {
        id: format!("s{num}"),
        num,
        title,
        preview: Some("Aus dem Gespräch mit Hafenblick.".into()),
        status: Status::Draft,
        creator_id: Some(creator.into()),
        creator: Some(creator.into()),
        creator_kind: kind_of(creator),
        assignee_id: Some(assignee.into()),
        assignee: Some(if assignee == me_id { "robin".into() } else { assignee.into() }),
        assignee_kind: kind_of(assignee),
        project_id: Some("hafenblick".into()),
        project: Some("hafenblick".into()),
        ..Task::default()
    };
    let row = |id: String, kind: InboxKind, task: Option<Task>, from: &str, created: String| InboxItem {
        id,
        kind,
        task,
        from: Some(from.into()),
        from_kind: kind_of(from),
        created_at: Some(created),
        ..Default::default()
    };
    // Only what this case needs: the pile of `fragen` without its question cards on top.
    mock.data.inbox.retain(|item| matches!(item.id.as_str(), "in-r1" | "in-77" | "in-78" | "in-79" | "in-80"));
    let topics = ["Raumplan", "Teilnehmerliste", "Einladung", "Catering", "Technik", "Moderation", "Protokoll", "Nachfassen"];
    let push = |mock: &mut Mock, num: u32, title: String, creator: &str, minutes: i64| {
        let task = draft(num, title, creator, &me_id);
        mock.data.tasks.push(task.clone());
        mock.data.inbox.push(row(format!("in-{num}"), InboxKind::Draft, Some(task), creator, ago(minutes)));
    };
    // Colleagues' agents propose to Robin, so their drafts wait (a draft of Robin's own agent
    // would be one line under Notiert). First go: 25 drafts within half an hour, three hours ago.
    for n in 0..25u32 {
        push(mock, 300 + n, format!("{} für den Workshop klären ({})", topics[n as usize % topics.len()], n + 1), "codex-mara", 210 - i64::from(n));
    }
    // Second go, after a long pause: 20 more.
    for n in 0..20u32 {
        push(mock, 330 + n, format!("Angebotsdetail {} prüfen", n + 1), "codex-mara", 60 - i64::from(n));
    }
    // A second agent: three drafts.
    for (n, title) in ["Messplan für den Pilot", "Sensoren bestellen", "Termin mit der Werkstatt"].into_iter().enumerate() {
        push(mock, 360 + n as u32, title.into(), "lotse-jonas", 45 - n as i64);
    }
    // The same agent much later: one draft, an ordinary card.
    push(mock, 370, "Fotos vom Workshop sortieren".into(), "lotse-jonas", 5);
    // The second question.
    let mut second = row("in-r6".into(), InboxKind::Request, None, "scout-robin", ago(18));
    let mut request: Request = serde_json::from_value(json!({
        "state": "pending",
        "question": {
            "question": "Soll ich die Testnachrichten an das ganze Team schicken?",
            "activity": "Ich bereite den Versand vor.",
            "blocker": "Der Versand wartet auf deine Antwort.",
            "options": ["Nur an mich", "An das ganze Team"],
            "recommended": "Nur an mich",
            "reason": "So stört der Test niemanden.",
            "fallback": "Ich schicke sie nur an dich."
        }
    })).unwrap_or_default();
    request.id = "r6".into();
    request.from = Some("scout-robin".into());
    request.owner_id = me_id.clone();
    request.created_at = ago(18);
    request.deadline = hence(6);
    second.request = Some(Box::new(request));
    mock.data.inbox.push(second);
    // A key request: two keys of a shared collection, one of them applies only after its
    // owner agrees too.
    let mut keys = row("in-k1".into(), InboxKind::Request, None, "scout-robin", ago(12));
    let mut request: Request = serde_json::from_value(json!({
        "state": "pending",
        "question": { "question": "Schlüssel für den Lantern-Testversand", "options": [] },
        "approval": { "review": {
            "batch": "kb-1",
            "stage": "person",
            "keys": ["lantern-test/LANTERN_TEST_TOKEN", "lantern-webhooks/LANTERN_WEBHOOK_SECRET"],
            "card": {
                "agent": { "id": "scout-robin", "handle": "scout-robin", "name": "scout-robin", "kind": "agent" },
                "person": { "id": me_id, "handle": "robin", "name": "Robin Albrecht", "kind": "human" },
                "reason": "Testnachrichten an das Lantern-Testkonto schicken",
                "minutes": 30,
                "machine": "werkstatt-mac",
                "items": [
                    { "bundle": "lantern-test", "purpose": "Testumgebung von Lantern Chat", "personal": false,
                      "keys": ["LANTERN_TEST_TOKEN"], "owner": { "id": me_id, "handle": "robin", "name": "Robin Albrecht", "kind": "human" } },
                    { "bundle": "lantern-webhooks", "purpose": "Webhooks der Werkstatt", "personal": false,
                      "keys": ["LANTERN_WEBHOOK_SECRET"], "owner": { "id": "jonas", "handle": "jonas", "name": "Jonas Weber", "kind": "human" },
                      "next": { "id": "jonas", "handle": "jonas", "name": "Jonas Weber", "kind": "human" } }
                ]
            }
        } }
    })).unwrap_or_default();
    request.id = "k1".into();
    request.from = Some("scout-robin".into());
    request.owner_id = me_id.clone();
    request.created_at = ago(12);
    request.deadline = hence(2);
    keys.request = Some(Box::new(request));
    mock.data.inbox.push(keys);
    // Today's wiki digest: four lines, one already settled.
    let line = |id: &str, kind: &str, label: &str, slug: &str, resolved: bool| DigestLine {
        id: id.into(),
        kind: kind.into(),
        label: label.into(),
        reference: slug.into(),
        action_id: slug.into(),
        resolved,
        resolution: resolved.then(|| "applied".into()),
        correction: None,
    };
    // Tonight's source check: a correction shown in full, then the hints that ask nothing.
    let mut correction = line("d-0", "doc_suggestion", "„Preisliste 2026“ laut Angebot Q1 korrigieren?", "preisliste-2026", false);
    correction.action_id = "sug-korrektur".into();
    correction.correction = Some(crate::api::Correction {
        passage: "Der Workshop-Tag kostet 1.200 Euro, Material inklusive.".into(),
        replacement: "Der Workshop-Tag kostet 1.350 Euro; Material wird getrennt berechnet.".into(),
        label: "Angebot Q1".into(),
        quote: "Tagessatz Workshop: 1.350 EUR netto. Materialkosten werden nach Aufwand abgerechnet.".into(),
    });
    // A correction whose source says a lot: too long to read whole on the stack.
    let mut long = line("d-8", "doc_suggestion", "„Verleih-Bedingungen“ laut Rahmenvertrag Werkstattverbund korrigieren?", "verleih-bedingungen", false);
    long.action_id = "sug-lang".into();
    long.correction = Some(crate::api::Correction {
        passage: "Geräte werden für höchstens drei Tage verliehen; die Kaution beträgt 50 Euro je Gerät und wird bei Rückgabe bar erstattet.".into(),
        replacement: "Geräte werden für höchstens fünf Werktage verliehen; die Kaution beträgt 80 Euro je Gerät und wird nach der Prüfung auf das Konto des Mitglieds überwiesen.".into(),
        label: "Rahmenvertrag Werkstattverbund".into(),
        quote: "§ 4 Leihfrist und Kaution. Mitglieder dürfen Geräte des Verbunds für höchstens fünf Werktage ausleihen. Für jedes Gerät wird eine Kaution von 80 Euro erhoben. Die Kaution wird nach Rückgabe und Prüfung des Geräts innerhalb von zehn Tagen auf das hinterlegte Konto des Mitglieds überwiesen. Barauszahlungen sind ab dem 1. Januar nicht mehr vorgesehen. Bei Schäden wird die Kaution mit den Reparaturkosten verrechnet; übersteigen diese die Kaution, stellt der Verbund den Rest in Rechnung.".into(),
    });
    let unbacked = line("d-6", "fact_flag", "Nicht belegt in „Raumplan“: Der große Raum fasst 40 Personen.", "raumplan", false);
    let mut twins = line("d-7", "task_duplicates", "Sehen gleich aus: Z-380 und Z-381 („Belege vom Workshop ablegen“).", "Z-380", false);
    twins.action_id = "tasks:380-381".into();
    let mut more = line("more", "more", "Und 3 weitere Punkte – sie kommen in den nächsten Tagen.", "", false);
    more.action_id = "more".into();
    let mut digest = row("in-d1".into(), InboxKind::MemoryDigest, None, "claude-robin", ago(240));
    digest.kind_name = "memory_digest".into();
    digest.digest = Some(Digest {
        day: Some(chrono::Local::now().format("%Y-%m-%d").to_string()),
        lines: vec![
            correction,
            long,
            unbacked,
            line("d-1", "doc_suggestion", "Neuer Stand für „Farnquadrat-Handbuch“ von @claude-robin übernehmen?", "farnquadrat-handbuch", false),
            line("d-2", "doc_draft", "Entwurf „Angebotsvorlage“ von @claude-robin freigeben?", "angebotsvorlage", false),
            line("d-3", "stale_doc", "Stimmt „Preisliste 2026“ noch?", "preisliste-2026", false),
            line("d-4", "dormant_project", "Lichtpunkt ruht seit drei Wochen. Aufwecken?", "lichtpunkt", false),
            line("d-5", "doc_suggestion", "Neuer Stand für „Raumplan“ übernommen", "raumplan", true),
            twins,
            more,
        ],
        summary: None,
    });
    mock.data.inbox.push(digest);
    // Notiert: a task claude-robin put on the list, an ended key grant, a withdrawn question.
    let mut assigned = draft(380, "Belege vom Workshop ablegen".into(), "claude-robin", &me_id);
    assigned.status = Status::Todo;
    mock.data.tasks.push(assigned.clone());
    mock.data.inbox.push(row("in-380".into(), InboxKind::Assigned, Some(assigned), "claude-robin", ago(50)));
    // The own agent changed one of Robin's pages; applied at once, one step to take it back.
    let mut change = row("in-c1".into(), InboxKind::DocChange, None, "claude-robin", ago(30));
    change.kind_name = "doc_change".into();
    change.title = Some("@claude-robin hat „Workshop-Ablauf“ geändert".into());
    change.patch = Some(json!({
        "doc": "workshop-ablauf", "docTitle": "Workshop-Ablauf", "agent": "claude-robin",
        "source": "eigene Seite", "fields": ["standMd"], "eventId": "ev-change-1",
        "before": "Start um 9 Uhr, Mittag um 12 Uhr.",
        "after": "Start um 9:30 Uhr, Mittag um 12:30 Uhr, Abschluss um 16 Uhr.",
    }));
    mock.data.inbox.push(change);
    let mut ended = row("in-e1".into(), InboxKind::KeyEnded, None, "scout-robin", ago(100));
    ended.kind_name = "key_ended".into();
    ended.title = Some("Zugriff von @scout-robin auf LANTERN_TEST_TOKEN aus „lantern-test“ beendet".into());
    ended.comment = Some("Abgerufen: LANTERN_TEST_TOKEN".into());
    mock.data.inbox.push(ended);
    let mut withdrawn = row("in-w1".into(), InboxKind::Request, None, "scout-robin", ago(80));
    let mut request: Request = serde_json::from_value(json!({
        "state": "withdrawn",
        "question": {
            "question": "Soll ich das alte Testkonto löschen?",
            "options": ["Ja", "Nein"],
            "withdrawal": { "by": "scout-robin", "reason": "Hat sich erledigt, das Konto ist schon weg." }
        }
    })).unwrap_or_default();
    request.id = "w1".into();
    request.from = Some("scout-robin".into());
    request.owner_id = me_id.clone();
    request.created_at = ago(80);
    request.deadline = hence(2);
    withdrawn.request = Some(Box::new(request));
    mock.data.inbox.push(withdrawn);
}

/// The morning's mix (all invented data, Robin Albrecht @robin): 57 task drafts from one agent's
/// meeting-note harvest, 3 drafts from a meeting import, 1 colleague mention, 1 colleague
/// assignment, the "Bereiche prüfen" recommendation, and 3 clean wiki duplicate merges now
/// settled quietly under Notiert (each with one-step undo). Wait count: 4 cards, not 62.
pub fn morgen(mock: &mut Mock) {
    fragen(mock);
    let me_id = mock.data.me.id.clone();
    mock.data.actors.push(Actor {
        id: "zack-ki".into(),
        handle: "zack-ki".into(),
        name: "Zack KI".into(),
        kind: "agent".into(),
        owner_id: Some(me_id.clone()),
        role: "member".into(),
        ..Actor::default()
    });
    let actors = mock.data.actors.clone();
    let kind_of = |id: &str| actors.iter().find(|a| a.id == id).map(|a| a.kind.clone());
    let task = |num: u32, title: String, status: Status, creator: &str, assignee: Option<&str>, project: &str, source: Option<&str>| Task {
        id: format!("m{num}"),
        num,
        title,
        preview: Some("Aus dem Gespräch mit Hafenblick.".into()),
        status,
        creator_id: Some(creator.into()),
        creator: Some(creator.into()),
        creator_kind: kind_of(creator),
        assignee_id: assignee.map(Into::into),
        assignee: assignee.map(|a| if a == me_id { "robin".into() } else { a.into() }),
        assignee_kind: assignee.and_then(kind_of),
        project_id: Some(project.into()),
        project: Some(project.into()),
        source_id: source.map(Into::into),
        ..Task::default()
    };
    let row = |id: String, kind: InboxKind, task: Option<Task>, from: &str, created: String| InboxItem {
        id,
        kind,
        task,
        from: Some(from.into()),
        from_kind: kind_of(from),
        created_at: Some(created),
        ..Default::default()
    };
    mock.data.tasks.clear();
    mock.data.done.clear();
    mock.data.inbox.clear();

    // 1. Human assignment from Mara.
    let assigned = task(
        501,
        "Texte für den Hafenblick-Workshop gegenlesen".into(),
        Status::Todo,
        "mara",
        Some(&me_id),
        "hafenblick",
        None,
    );
    mock.data.tasks.push(assigned.clone());
    mock.data.inbox.push(row("m-assigned".into(), InboxKind::Assigned, Some(assigned), "mara", ago(90)));

    // 2. Human mention from Jonas.
    let discussed = task(
        502,
        "Ablauf für das Pilot-Treffen abstimmen".into(),
        Status::Todo,
        "jonas",
        Some("jonas"),
        "lichtpunkt",
        None,
    );
    mock.data.tasks.push(discussed.clone());
    let mut mention = row("m-mention".into(), InboxKind::Mention, Some(discussed), "jonas", ago(45));
    mention.comment_id = Some("mc-1".into());
    mention.comment = Some("@robin passt dir Donnerstag 10 Uhr für den Durchlauf?".into());
    mock.data.inbox.push(mention);

    // 3. 57 harvested drafts from one agent (@claude-robin) -> 1 burst card.
    let topics = ["Raumplan", "Teilnehmerliste", "Einladung", "Catering", "Technik", "Moderation", "Protokoll", "Nachfassen"];
    for n in 0..57u32 {
        let draft = task(
            600 + n,
            format!("{} für den Workshop klären ({})", topics[n as usize % topics.len()], n + 1),
            Status::Draft,
            "claude-robin",
            Some(&me_id),
            "hafenblick",
            Some("harvest-notizen"),
        );
        mock.data.tasks.push(draft.clone());
        mock.data.inbox.push(row(format!("m-h-{n}"), InboxKind::Draft, Some(draft), "claude-robin", ago(180 - i64::from(n % 15))));
    }

    // 4. 3 meeting-import drafts from @claude-robin -> 1 burst card.
    for (n, title) in [
        "Angebot an Hafenblick nachfassen",
        "Testdaten aus dem Gespräch ablegen",
        "Termin mit Werkstatt bestätigen",
    ]
    .into_iter()
    .enumerate()
    {
        let draft = task(
            700 + n as u32,
            title.into(),
            Status::Draft,
            "claude-robin",
            Some(&me_id),
            "hafenblick",
            Some("meeting-import"),
        );
        mock.data.tasks.push(draft.clone());
        mock.data.inbox.push(row(format!("m-i-{n}"), InboxKind::Draft, Some(draft), "claude-robin", ago(30 - n as i64)));
    }

    // 5. "Bereiche prüfen" (Notiert only, never waits).
    mock.data.area_review = Some("m-areas".into());

    // 6. 3 clean wiki duplicate merges settled automatically by upkeep -> Notiert with undo.
    for (n, (slug, title, dup, before, after)) in [
        (
            "lieferplan-nordlicht",
            "Lieferplan Nordlicht",
            "Lieferplan Nordlichts",
            "Lieferung jeden zweiten Mittwoch.",
            "Lieferung jeden zweiten Mittwoch. Kontakt ist Mara Lindqvist.",
        ),
        (
            "workshop-ablauf",
            "Workshop-Ablauf",
            "Workshop-Ablaufs",
            "Start um 9:30 Uhr, Mittag um 12:30 Uhr.",
            "Start um 9:30 Uhr, Mittag um 12:30 Uhr. Abschlussrunde um 16:00 Uhr.",
        ),
        (
            "versand-atelier",
            "Versand Atelier",
            "Versand Ateliers",
            "Paketdienst Kieselpost.",
            "Paketdienst Kieselpost. Abholung täglich um 15 Uhr.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut change = row(format!("m-doc-{n}"), InboxKind::DocChange, None, "zack-ki", ago(120 - n as i64));
        change.kind_name = "doc_change".into();
        change.title = Some(format!("@zack-ki hat „{title}“ geändert"));
        change.patch = Some(json!({
            "doc": slug,
            "docTitle": title,
            "agent": "zack-ki",
            "source": format!("Zusammenführung mit „{dup}“"),
            "fields": ["standMd"],
            "eventId": format!("ev-merge-{n}"),
            "before": before,
            "after": after,
        }));
        mock.data.inbox.push(change);
    }
}

/// The acceptance case of PR #113, as a person's Inbox had it (all invented, Robin Albrecht
/// @robin), the same seed as `apps/web/src/server/inbox-acceptance.test.ts`: a task Mara gave,
/// a takeover linked to the agent's task, two key requests from @cursor-robin on another
/// machine, two approvals already answered (only behind their links), thirty drafts
/// @notes-robin made from meeting notes, eleven withdrawn questions and four "connected"
/// notes. Four cards wait; the drafts are one line under Notiert.
pub fn annahme(mock: &mut Mock) {
    fragen(mock);
    let me_id = mock.data.me.id.clone();
    for handle in ["cursor-robin", "notes-robin"] {
        mock.data.actors.push(Actor {
            id: handle.into(),
            handle: handle.into(),
            name: handle.into(),
            kind: "agent".into(),
            owner_id: Some(me_id.clone()),
            role: "member".into(),
            ..Actor::default()
        });
    }
    let actors = mock.data.actors.clone();
    let kind_of = |id: &str| actors.iter().find(|a| a.id == id).map(|a| a.kind.clone());
    let task = |num: u32, title: &str, status: Status, creator: &str, assignee: &str| Task {
        id: format!("a{num}"),
        num,
        title: title.into(),
        status,
        creator_id: Some(creator.into()),
        creator: Some(creator.into()),
        creator_kind: kind_of(creator),
        assignee_id: Some(assignee.into()),
        assignee: Some(if assignee == me_id { "robin".into() } else { assignee.into() }),
        assignee_kind: kind_of(assignee),
        project_id: Some("hafenblick".into()),
        project: Some("hafenblick".into()),
        ..Task::default()
    };
    let row = |id: String, kind: InboxKind, task: Option<Task>, from: &str, created: String| InboxItem {
        id,
        kind,
        task,
        from: Some(from.into()),
        from_kind: kind_of(from),
        created_at: Some(created),
        ..Default::default()
    };
    let request = |id: &str, from: &str, created: String, value: serde_json::Value| {
        let mut request: Request = serde_json::from_value(value).unwrap_or_default();
        request.id = id.into();
        request.from = Some(from.into());
        request.owner_id = me_id.clone();
        request.created_at = created;
        if request.deadline.is_empty() {
            request.deadline = hence(48);
        }
        request
    };
    mock.data.tasks.clear();
    mock.data.done.clear();
    mock.data.inbox.clear();
    mock.comments.clear();

    // 1. A task a person gave Robin.
    let given = task(501, "Angebot für den Hafenblick-Workshop gegenlesen", Status::Todo, "mara", &me_id);
    mock.data.tasks.push(given.clone());
    mock.data.inbox.push(row("a-assigned".into(), InboxKind::Assigned, Some(given), "mara", ago(95)));

    // 2. The takeover, linked to the agent's own task.
    let linked = task(502, "Live-Schlüssel beim Zahlungsanbieter anlegen und eintragen", Status::Doing, "claude-robin", "claude-robin");
    mock.data.tasks.push(linked.clone());
    let mut takeover = row("a-takeover".into(), InboxKind::Request, None, "claude-robin", ago(40));
    let mut asked = request("6b0c8f8e-3f2a-4a8e-9a39-2f3c1f0b7d21", "claude-robin", ago(40), json!({
        "state": "pending",
        "question": {
            "question": "Bestätigungslink in der Mail des Zahlungsanbieters öffnen, dann im Dashboard bestätigen",
            "activity": "Bitte übernimm kurz.",
            "blocker": "Postfach robin@example.test, Mail „Bestätige dein Konto“",
            "fallback": "Ich warte mit diesem Schritt."
        },
        "action": { "where": "Postfach robin@example.test, Mail „Bestätige dein Konto“" }
    }));
    asked.task = Some(502);
    asked.task_title = Some(linked.title.clone());
    takeover.request = Some(Box::new(asked));
    mock.data.inbox.push(takeover);

    // 3. Two key requests from another of Robin's agents on another machine.
    for (n, (key, reason, minutes)) in [
        ("LIVE_KEY", "Live-Zahlungen im Shop einrichten", 30),
        ("WEBHOOK_SECRET", "Webhook der Zahlungen prüfen", 15),
    ]
    .into_iter()
    .enumerate()
    {
        let mut card = row(format!("a-key-{n}"), InboxKind::Request, None, "cursor-robin", ago(20 - n as i64));
        card.request = Some(Box::new(request(&format!("a-k{n}"), "cursor-robin", ago(20 - n as i64), json!({
            "state": "pending",
            "deadline": hence(2),
            "question": { "question": format!("Schlüssel zahlung/{key} für @cursor-robin"), "options": [] },
            "approval": { "review": {
                "batch": format!("akb-{n}"),
                "stage": "person",
                "keys": [format!("zahlung/{key}")],
                "card": {
                    "agent": { "id": "cursor-robin", "handle": "cursor-robin", "name": "cursor-robin", "kind": "agent" },
                    "person": { "id": me_id, "handle": "robin", "name": "Robin Albrecht", "kind": "human" },
                    "reason": reason,
                    "minutes": minutes,
                    "machine": "werkstatt-mac",
                    "items": [{ "bundle": "zahlung", "purpose": "Zahlungsanbieter", "personal": false,
                        "keys": [key], "owner": { "id": me_id, "handle": "robin", "name": "Robin Albrecht", "kind": "human" } }]
                }
            } }
        }))));
        mock.data.inbox.push(card);
    }

    // 4. Two approvals Robin already answered: gone from the Inbox, reachable by their link.
    for (n, (verdict, list)) in [("yes", "A"), ("no", "B")].into_iter().enumerate() {
        mock.handoffs.settled.push(json!({
            "id": format!("5d1e2f30-7a4b-4c5d-8e6f-00000000000{n}"),
            "createdAt": ago(300),
            "deadline": hence(24),
            "ownerId": me_id,
            "requesterId": "claude-robin",
            "from": "claude-robin",
            "state": "answered",
            "verdict": verdict,
            "answer": verdict,
            "answeredAt": ago(240 - n as i64 * 10),
            "question": { "question": format!("Newsletter an die Liste {list} senden"), "options": [] },
            "approval": { "fingerprint": format!("newsletter-{list}"), "payload": {
                "kind": "send-external",
                "target": format!("Newsletter an die Liste {list} senden"),
                "values": [{ "name": "liste", "value": list }]
            } }
        }));
    }

    // 4b. Two takeovers outside the loaded pile, reachable by their link: one still waits, one
    // ran out and the agent went on with its fallback.
    for (n, state) in [(7, "pending"), (8, "fallback")] {
        let expired = state == "fallback";
        mock.handoffs.settled.push(json!({
            "id": format!("5d1e2f30-7a4b-4c5d-8e6f-00000000000{n}"),
            "asksYou": !expired,
            "createdAt": ago(500),
            "deadline": if expired { ago(30) } else { hence(24) },
            "fallbackAt": expired.then(|| ago(30)),
            "ownerId": me_id,
            "requesterId": "claude-robin",
            "from": "claude-robin",
            "state": state,
            "question": {
                "question": "DNS-Eintrag beim Domainanbieter setzen",
                "activity": "Bitte übernimm kurz.",
                "blocker": "Domainanbieter, Bereich DNS",
                "fallback": "Ich lasse die alte Domain aktiv."
            },
            "action": { "where": "Domainanbieter, Bereich DNS" }
        }));
    }

    // 4c. A hand-over Robin's agent sent to Mara's: Robin reads it, Mara decides.
    mock.handoffs.settled.push(json!({
        "id": "5d1e2f30-7a4b-4c5d-8e6f-000000000009",
        "createdAt": ago(90),
        "deadline": hence(24),
        "ownerId": me_id,
        "reviewerId": "mara",
        "requesterId": "claude-robin",
        "from": "claude-robin",
        "to": "codex-mara",
        "state": "pending",
        "asksYou": false,
        "question": { "question": "Übersetzung der Startseite prüfen", "options": [] },
        "handoff": { "capability": "uebersetzung" }
    }));

    // 5. Thirty drafts @notes-robin made from meeting notes: Robin's own agent, so Notiert.
    for n in 1..=30u32 {
        let draft = task(600 + n, &format!("Aus den Meeting-Notizen {n}"), Status::Draft, "notes-robin", &me_id);
        mock.data.tasks.push(draft.clone());
        mock.data.inbox.push(row(format!("a-d-{n}"), InboxKind::Draft, Some(draft), "notes-robin", ago(70 - i64::from(n))));
    }

    // 6. Eleven withdrawn questions and four "connected" notes.
    for n in 1..=11i64 {
        let mut withdrawn = row(format!("a-w-{n}"), InboxKind::Request, None, "claude-robin", ago(60 * 24 * (n + 1)));
        withdrawn.action = Some("withdrawn".into());
        withdrawn.request = Some(Box::new(request(&format!("a-w{n}"), "claude-robin", ago(60 * 24 * (n + 1)), json!({
            "state": "withdrawn",
            "question": {
                "question": format!("Alte Frage {n}"),
                "options": ["Ja", "Nein"],
                "withdrawal": { "by": "claude-robin", "reason": "Nicht mehr nötig" }
            }
        }))));
        mock.data.inbox.push(withdrawn);
    }
    for n in 1..=4i64 {
        let mut connected = row(format!("a-c-{n}"), InboxKind::AgentConnected, None, "claude-robin", ago(30 * n));
        connected.kind_name = "agent_connected".into();
        connected.title = Some(format!("@agent-{n} ist verbunden"));
        mock.data.inbox.push(connected);
    }
}
