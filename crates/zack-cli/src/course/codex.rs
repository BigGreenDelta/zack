//! The record of Codex: one JSON object per line, below `sessions`.
use super::Step;
use serde_json::{Value, json};

pub fn steps(line: &Value) -> Vec<Step> {
    let payload = &line["payload"];
    let kind = payload["type"].as_str();
    let step = match (line["type"].as_str(), kind) {
        (Some("event_msg"), Some("task_started")) => Some(Step::Began),
        (Some("event_msg"), Some("task_complete" | "turn_aborted")) => Some(Step::Ended),
        (Some("response_item"), Some(kind)) => call(kind, payload),
        _ => None,
    };
    step.into_iter().collect()
}
fn call(kind: &str, payload: &Value) -> Option<Step> {
    let input = match kind {
        // Its input is JSON inside a text.
        "function_call" => {
            let text = payload["arguments"].as_str().unwrap_or_default();
            serde_json::from_str(text).unwrap_or_default()
        }
        "custom_tool_call" => payload["input"].clone(),
        "local_shell_call" => json!({"command":payload["action"]["command"]}),
        "web_search_call" => Value::Null,
        _ => return None,
    };
    let name = payload["name"].as_str();
    let tool = match (kind, name, payload["namespace"].as_str()) {
        ("local_shell_call", ..) => "shell".into(),
        ("web_search_call", ..) => "web_search".into(),
        (_, Some(name), Some(space)) => format!("{}__{name}", space.trim_end_matches('_')),
        (_, name, None) => name?.to_owned(),
        _ => return None,
    };
    // It only waits for the command that it began before.
    (tool != "write_stdin").then_some(Step::Call { tool, input })
}
