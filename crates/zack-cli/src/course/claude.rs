//! The record of Claude Code: one JSON object per line, below `projects`.
use super::Step;
use serde_json::Value;

pub fn steps(line: &Value) -> Vec<Step> {
    // Its helpers write into the same file in some versions. They are not the session.
    if line["isSidechain"] == true {
        return vec![];
    }
    let content = &line["message"]["content"];
    let blocks = || content.as_array().into_iter().flatten();
    match line["type"].as_str() {
        Some("assistant") => {
            let calls = blocks().filter(|b| b["type"] == "tool_use");
            let calls = calls.filter_map(|b| {
                Some(Step::Call {
                    tool: b["name"].as_str()?.to_owned(),
                    input: b["input"].clone(),
                })
            });
            calls.collect()
        }
        // The results of tools stand in lines of the same kind.
        Some("user") if line["isMeta"] != true => {
            let said = content.is_string() || blocks().any(|b| b["type"] == "text");
            let result = blocks().any(|b| b["type"] == "tool_result");
            Vec::from_iter((said && !result).then_some(Step::Began))
        }
        _ => vec![],
    }
}
