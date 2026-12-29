//! Everything an agent is told before it asks. The limits stand in `what_an_agent_reads_stays_small`.
use crate::WebAccess;
use std::borrow::Cow;

pub const MCP_TOOLS_LIST_JSON: &str = r##"{"tools":[{"name":"zack_read","description":"Read Zack. ops with {\"name\":op} shows the input of op.","inputSchema":{"type":"object","properties":{"op":{"type":"string","enum":["prime","ops","search","directory","inbox.list","event.list","project.list","contact.list","issue.list","issue.get","proposal.list","page.get","page.history","fact.list","request.list","request.wait","key.list","key.get","connector.list"]},"input":{"type":"object"}},"required":["op"]},"annotations":{"readOnlyHint":true,"destructiveHint":false}},{"name":"zack_write","description":"Change Zack. Text only, never a secret. Repeat a lost call with the same idempotency_key.","inputSchema":{"type":"object","properties":{"op":{"type":"string","enum":["event.undo","project.save","milestone.save","cycle.save","label.save","view.save","contact.save","note.save","issue.create","issue.update","issue.transition","issue.relate","issue.comment","page.save","fact.record","request.ask","request.handoff","request.claim","request.answer","request.deliver","request.stop","key.collection","key.request","key.ssh","key.call"]},"input":{"type":"object"},"idempotency_key":{"type":"string"}},"required":["op","input"]}}]}"##;

/// The `tools/list` result of a server, with the operations for the web that it has. Nothing
/// else ever changes in it.
pub fn tools_list(web: WebAccess) -> Cow<'static, str> {
    const LAST: &str = r#""connector.list"]"#;
    const LAST_WRITE: &str = r#""key.call"]"#;
    if web == WebAccess::None {
        return MCP_TOOLS_LIST_JSON.into();
    }
    let reads =
        MCP_TOOLS_LIST_JSON.replacen(LAST, r#""connector.list","web.search","web.read"]"#, 1);
    match web {
        WebAccess::Browses => reads
            .replacen(LAST_WRITE, r#""key.call","web.browse"]"#, 1)
            .into(),
        _ => reads.into(),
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
    /// A client may allow `zack_read` once for good, so nothing that writes may stand there.
    #[test]
    fn the_tools_hold_the_registry() {
        for web in [WebAccess::None, WebAccess::Reads, WebAccess::Browses] {
            let list: Value = serde_json::from_str(&tools_list(web)).unwrap();
            let tools = list["tools"].as_array().unwrap();
            let names = |tool: &Value| -> Vec<String> {
                let ops = tool["inputSchema"]["properties"]["op"]["enum"].clone();
                serde_json::from_value(ops).unwrap()
            };
            assert_eq!(tools.len(), 2);
            for tool in tools {
                let listed = offered(web).filter(|op| op.listed);
                let own = listed.filter(|op| op.tool() == tool["name"].as_str());
                let own: Vec<_> = own.map(|op| op.name).collect();
                assert_eq!(names(tool), own);
                let reads = names(tool)
                    .iter()
                    .all(|n| callable(n).is_some_and(|op| op.kind == Kind::Read));
                assert_eq!(tool["annotations"]["readOnlyHint"] == true, reads);
                assert_eq!(tool["annotations"]["destructiveHint"] == false, reads);
            }
        }
        assert_eq!(tools_list(WebAccess::None), MCP_TOOLS_LIST_JSON);
        assert!(!MCP_TOOLS_LIST_JSON.contains("web."));
    }
}
