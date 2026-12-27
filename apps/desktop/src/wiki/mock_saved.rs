//! Ours: the saved chats of the `--mock` wiki (`source.list` with `saved`, `source.get`).

use super::{Mock, missing};
use crate::api::Result;
use serde_json::{Value, json};

const CHATS: [(&str, &str, &str, bool, &str, i64); 3] = [
    ("5a3c0de1-0000-4000-8000-000000000001", "Chat 2026-12-02: which glaze runs least", "waiting", true, "Keep the firing temperatures", 1), // i18n-ignore: demo chat
    ("5a3c0de1-0000-4000-8000-000000000002", "Chat 2026-12-01: shelf labels", "sorting", false, "", 2), // i18n-ignore: demo chat
    ("5a3c0de1-0000-4000-8000-000000000003", "Chat 2026-11-28: how the kiln is cooled", "sorted", false, "The order of the steps", 5), // i18n-ignore: demo chat
];

fn chat(index: usize) -> Value {
    let (id, title, state, urgent, note, days) = CHATS[index];
    json!({
        "id": id, "title": title, "occurredAt": super::memory::ago(days), "meta": {},
        "saved": { "state": state, "urgent": urgent, "note": (!note.is_empty()).then_some(note), "finishedAt": null },
        "pages": if state == "sorted" { json!([{ "slug": "farnquadrat-handbuch", "title": "Farnquadrat", "draft": true }]) } else { json!([]) },
    })
}

/// What the mock's `search` finds among the saved chats.
pub fn saved_hits(needle: &str) -> Vec<crate::api::SavedHit> {
    CHATS
        .iter()
        .filter(|(id, title, ..)| title.to_lowercase().contains(needle) || needle.contains(id))
        .map(|(id, title, ..)| crate::api::SavedHit { id: (*id).into(), title: (*title).into() })
        .collect()
}

impl Mock {
    pub(super) fn saved_call(&self, op: &str, body: &Value) -> Option<Result<(Value, Vec<String>)>> {
        match op {
            "source.list" => {
                let from = body["offset"].as_u64().unwrap_or(0) as usize;
                Some(Ok(((from..CHATS.len()).map(chat).collect(), vec![])))
            }
            "source.get" => Some(
                CHATS
                    .iter()
                    .position(|(id, ..)| body["id"] == *id)
                    .map(|index| {
                        let mut found = chat(index);
                        if body["text"] == true {
                            found["text"] = "## User, 2026-11-28 10:00\n\nHow long does the kiln cool before we open it?\n\n## Assistant, 2026-11-28 10:01\n\nBelow **100 °C**, so about twelve hours:\n\n- lid closed until 200 °C\n- then one finger open\n".into(); // i18n-ignore: demo chat
                        }
                        (found, vec![])
                    })
                    .ok_or_else(|| missing("Source")), // i18n-ignore: the server's word
            ),
            _ => None,
        }
    }
}
