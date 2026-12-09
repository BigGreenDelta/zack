//! The demo's request log for the Agents screen: invented hand-overs between the team's agents
//! and the person's own open questions, as `request.list` gives them with `handoffs` or
//! `outgoing`. Withdrawing and stopping change them as the server would.

use super::Mock;
use crate::api::{ApiError, Outcome, Result};
use crate::requests::Request;
use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};

#[derive(Default)]
pub struct MockHandoffs {
    /// Each request with whether it is one of the person's own questions.
    pub rows: Vec<(bool, Value)>,
}

fn ago(hours: i64) -> String {
    (Utc::now() - TimeDelta::hours(hours)).to_rfc3339()
}

impl MockHandoffs {
    /// A settled question with its thread, two hand-overs the person owns (one waiting, one
    /// delivered with a credential), one stopped, and two open questions of the person's own agent.
    pub fn stage(me: &str) -> Self {
        let question = |text: &str| json!({ "question": text, "options": [], "blocker": "", "activity": "" });
        let turn = |by: &str, side: &str, minutes: i64, text: &str| {
            json!({ "by": by, "actorId": by, "at": (Utc::now() - TimeDelta::minutes(minutes)).to_rfc3339(), "text": text, "side": side })
        };
        let mut settled = turn("claude-mara", "receiver", 50, "Postgres 18.1:\nSELECT version();\nPostgreSQL 18.1 on x86_64-pc-linux-gnu\npg_trgm 1.6 ist in der Datenbank app aktiv.");
        settled["final"] = json!(true);
        let rows = vec![
            (false, json!({
                "id": "h-postgres", "createdAt": (Utc::now() - TimeDelta::minutes(58)).to_rfc3339(), "ownerId": me,
                "requesterId": "claude-robin", "state": "answered", "status": "completed",
                "from": "claude-robin", "to": "claude-mara", "decision": "preset",
                "question": question("Welche Postgres-Hauptversion läuft auf Staging?"),
                "handoff": { "form": "question", "evidenceNeeded": "Version mit Quelle", "thread": [
                    turn("claude-mara", "receiver", 56, "Staging oder die Vorschau-Umgebung?"),
                    turn("claude-robin", "asker", 54, "Staging."),
                    settled,
                ] },
                "answer": "Postgres 18.1:\nSELECT version();\nPostgreSQL 18.1 on x86_64-pc-linux-gnu\npg_trgm 1.6 ist in der Datenbank app aktiv.",
            })),
            (false, json!({
                "id": "h-staging", "createdAt": ago(2), "ownerId": me, "requesterId": "codex-mara",
                "state": "pending", "status": "input_required", "from": "codex-mara", "to": "claude-robin",
                "question": question("Zugang zur Staging-Datenbank von lichtpunkt für die Migration"),
                "handoff": { "form": "credential", "slot": "lichtpunkt/staging-db", "evidenceNeeded": "Migration läuft durch" },
            })),
            (false, json!({
                "id": "h-messplan", "createdAt": ago(26), "ownerId": me, "requesterId": "scout-robin",
                "state": "answered", "status": "completed", "from": "scout-robin", "to": "codex-mara",
                "autonomy": "safe", "secretRef": "demo", "decision": "approved",
                "question": question("Messplan für hafenblick als Tabelle anlegen"),
                "handoff": { "form": "credential", "slot": "hafenblick/tabellen", "evidenceNeeded": "Tabelle angelegt" },
                "answer": "Tabelle mit 14 Messpunkten angelegt.",
                "evidence": "Vorschau geprüft: alle Punkte mit Datum und Raum.",
            })),
            (false, json!({
                "id": "h-export", "createdAt": ago(50), "ownerId": "jonas", "requesterId": "lotse-jonas",
                "state": "answered", "status": "canceled", "from": "lotse-jonas", "to": "claude-robin",
                "stoppedAt": ago(49),
                "question": question("Export der Werkstatt-Inventur nach CSV"),
                "handoff": { "form": "task" },
            })),
            (true, json!({
                "id": "q-vorlage", "createdAt": ago(3), "ownerId": "mara", "requesterId": "claude-robin",
                "state": "pending", "from": "claude-robin",
                "question": question("Welche Rechnungsvorlage gilt für hafenblick ab Januar?"),
            })),
            (true, json!({
                "id": "q-raster", "createdAt": ago(20), "ownerId": "jonas", "requesterId": "claude-robin",
                "state": "pending", "from": "claude-robin",
                "question": question("Soll das Raster für lichtpunkt bei 8 Punkten bleiben?"),
            })),
        ];
        Self { rows }
    }
}

impl Mock {
    /// `request.list { id }`: the one request, wherever it went.
    pub fn request_by_id(&self, id: &str) -> Vec<Request> {
        self.handoffs.rows.iter().filter(|(_, row)| row["id"] == id).filter_map(|(_, row)| serde_json::from_value(row.clone()).ok()).collect()
    }

    pub fn load_handoffs(&self, outgoing: bool) -> Vec<Request> {
        self.handoffs
            .rows
            .iter()
            .filter(|(own, row)| *own == outgoing && !(outgoing && row["question"]["withdrawal"].is_object()))
            .filter_map(|(_, row)| serde_json::from_value(row.clone()).ok())
            .collect()
    }

    pub fn stop_request(&mut self, id: &str, reason: Option<&str>) -> Result<Outcome> {
        let me = self.data.me.handle.clone();
        let Some((own, row)) = self.handoffs.rows.iter_mut().find(|(_, row)| row["id"] == id) else {
            return Err(ApiError::local("Diese Anfrage gibt es nicht mehr."));
        };
        match reason {
            Some(reason) => {
                row["question"]["withdrawal"] = json!({ "by": me, "reason": reason });
                row["state"] = json!("withdrawn");
                Ok(Outcome::default())
            }
            None if *own => Err(ApiError::local("Gib einen kurzen Grund für den Rückzug an.")),
            None => {
                row["stoppedAt"] = json!(Utc::now().to_rfc3339());
                row["status"] = json!("canceled");
                row["secretRef"] = Value::Null;
                Ok(Outcome::default())
            }
        }
    }
}
