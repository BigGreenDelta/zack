//! Everything an agent is told before it asks. The limits stand in `what_an_agent_reads_stays_small`.
use std::borrow::Cow;

pub const MCP_TOOLS_LIST_JSON: &str = r##"{"tools":[{"name":"zack_read","description":"Read Zack. ops with {\"name\":op} shows the input of op.","inputSchema":{"type":"object","properties":{"op":{"type":"string","description":"Every day: prime, search, issue.list, issue.get, page.get, request.list. ops with {} lists the rest."},"input":{"type":"object"}},"required":["op"]},"annotations":{"readOnlyHint":true,"destructiveHint":false}},{"name":"zack_write","description":"Change Zack. Text only, never a secret. Repeat a lost call with the same idempotency_key.","inputSchema":{"type":"object","properties":{"op":{"type":"string","description":"Every day: issue.create, issue.update, issue.transition, issue.comment, page.save, request.ask, request.answer, request.deliver, key.request, key.call. zack_read op ops lists the rest."},"input":{"type":"object"},"idempotency_key":{"type":"string"}},"required":["op","input"]}}]}"##;

/// The `tools/list` result of a server, with or without the two operations for the web. Nothing
/// else ever changes in it.
pub fn tools_list(web: bool) -> Cow<'static, str> {
    const LAST: &str = "request.list. ops with {} lists";
    match web {
        true => MCP_TOOLS_LIST_JSON
            .replacen(
                LAST,
                "request.list, web.search, web.read. ops with {} lists",
                1,
            )
            .into(),
        false => MCP_TOOLS_LIST_JSON.into(),
    }
}

pub const BASE_SKILL_MD: &str = r##"---
name: zack
description: Use a key stored in Zack, or Zack without its tools.
---
You never see a key. Request it with key.request for the installation that uses it. Then `zack keys call collection/NAME GET /path` for a web API, or `zack keys run collection/NAME -- command`.
Without the tools: `zack prime`, `zack ops --name issue.update`, `zack op issue.update` with the input on stdin.
"##;

/// What a client shows its model when a session starts. The text never changes, because clients
/// keep the first one they saw. What waits right now is in `prime`.
pub fn instructions(woken: bool) -> String {
    let answer = match woken {
        true => "Zack wakes this session with the answer.",
        false => "The answer waits in prime when this session continues.",
    };
    format!(
        "Zack holds this team's issues, decisions, approvals and knowledge. Start with zack_read op prime: it lists what waits for you. If a person or another agent has to decide, send the request, save where you stand in the issue's stand and end your turn. {answer} Only request.list with its id proves an answer."
    )
}

/// The instructions with the house rules below, when somebody wrote some.
pub fn instructed(woken: bool, rules: &str) -> String {
    match rules {
        "" => instructions(woken),
        rules => format!("{}\n\n{rules}", instructions(woken)),
    }
}

/// A `prime` reply of a running session says the rules it started with: a change is for the next one.
pub fn keep_rules(data: &mut serde_json::Value, rules: &str) {
    if let Some(data) = data.as_object_mut() {
        data.remove("rules");
        if !rules.is_empty() {
            data.insert("rules".into(), rules.into());
        }
    }
}

/// What an agent has to send with a page, in `ops` and in the refusal.
pub const PAGE_PROOF: &str = "An agent sends evidence: a note and as source_ref an issue, comment, page, fact, project or contact it can read. A request is no source. A quote is word for word from the source.";

/// The answer to a tool of an earlier version.
pub const OLD_TOOL: &str = "Zack has two tools now: zack_read and zack_write. Start a new session.";
pub fn is_old_tool(name: &str) -> bool {
    name.starts_with("zack_") && !matches!(name, "zack_read" | "zack_write")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, registry::*};
    use serde_json::Value;
    #[test]
    fn the_contract_quotes_what_is_sent() {
        let doc = include_str!("../../../docs/API_CONTRACT.md");
        for text in [
            MCP_TOOLS_LIST_JSON,
            BASE_SKILL_MD,
            &instructions(true),
            &instructions(false),
        ] {
            assert!(doc.contains(text), "{text}");
        }
    }
    /// The list names what an agent needs every day and leaves the rest to `ops`, so it does not grow
    /// with every operation. A client may allow `zack_read` once for good, so nothing that writes may
    /// stand there.
    #[test]
    fn the_tools_name_what_an_agent_needs_every_day() {
        let list: Value = serde_json::from_str(MCP_TOOLS_LIST_JSON).unwrap();
        let tools = list["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        let needed: [&[&str]; 2] = [
            &["prime", "ops", "search", "issue.get", "page.get"],
            &["issue.update", "page.save", "request.ask", "key.call"],
        ];
        for (tool, needed) in tools.iter().zip(needed) {
            let op = &tool["inputSchema"]["properties"]["op"];
            assert!(op["enum"].is_null());
            let told = op["description"].as_str().unwrap();
            let (names, rest) = told
                .strip_prefix("Every day: ")
                .and_then(|told| told.split_once(". "))
                .unwrap();
            assert!(rest.contains("ops"), "{rest}");
            let names: Vec<_> = names.split(", ").chain(["ops"]).collect();
            for name in needed {
                assert!(names.contains(name), "{name}");
            }
            let own: Vec<_> = names[..names.len() - 1]
                .iter()
                .map(|name| described().find(|op| op.name == *name).unwrap())
                .collect();
            assert!(
                own.iter()
                    .all(|op| op.listed && op.tool() == tool["name"].as_str())
            );
            let reads = own.iter().all(|op| op.kind == Kind::Read);
            assert_eq!(tool["annotations"]["readOnlyHint"] == true, reads);
            assert_eq!(tool["annotations"]["destructiveHint"] == false, reads);
        }
        // Whatever is not in the list is one call away.
        let all = serde_json::from_str("{}").unwrap();
        for web in [false, true] {
            let all = ops_for_agents(&all, web, &[]).unwrap();
            let all: Vec<String> = serde_json::from_value(all["names"].clone()).unwrap();
            let listed = offered(web).filter(|op| op.listed).map(|op| op.name);
            assert_eq!(all, listed.collect::<Vec<_>>());
        }
        assert_eq!(tools_list(false), MCP_TOOLS_LIST_JSON);
        assert!(!MCP_TOOLS_LIST_JSON.contains("web."));
        let list: Value = serde_json::from_str(&tools_list(true)).unwrap();
        let told = &list["tools"][0]["inputSchema"]["properties"]["op"]["description"];
        assert!(told.as_str().unwrap().contains(", web.search, web.read. "));
    }
}
