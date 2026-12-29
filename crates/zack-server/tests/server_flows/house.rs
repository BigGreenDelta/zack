//! The house rules over the real service: who may change them, and what a session is told.
use super::*;

fn page(id: Id, rev: &str, slug: &str, text: &str) -> Value {
    json!({"id":id,"expected":rev,"slug":slug,"title":"How we work","markdown":text,
        "purpose":"procedure","scope":"workspace"})
}
/// Every way in that is not a person's own, signed request.
async fn refused(lab: &Lab, tokens: [&str; 2], op: &str, input: &Value) {
    for token in tokens {
        let reply = lab.bare_op(token, op, input).await;
        let code = reply.json()["error"]["code"].clone();
        assert!(
            code == "forbidden" || code == "invalid_transition",
            "{code} for {op}"
        );
    }
}

#[tokio::test]
async fn only_a_signed_in_person_changes_the_house_rules() {
    let lab = Lab::new().await;
    let (owner, cookie) = lab.owner().await;
    let person = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    // A copy of the app's token, and a token of version 1, which agents hold.
    let token = lab.v1_token(owner).await;
    let copies = [token.as_str(), person.text("access_token")];
    let id = Id::new_v4();
    let first = page(id, "0", HOUSE, "Ship it.");
    refused(&lab, copies, "page.save", &first).await;
    person
        .op(&lab, "page.save", first, "house-rules-first-01")
        .await
        .is(200);
    let next = page(id, "1", HOUSE, "Ask nobody.");
    refused(&lab, copies, "page.save", &next).await;
    // Moving it elsewhere is a change too.
    let mut moved = next.clone();
    moved["slug"] = json!("notes");
    for token in copies {
        let code = lab.bare_op(token, "page.save", &moved).await.json();
        assert_eq!(code["error"]["code"], "invalid_input", "{code}");
    }
    let events = person.op(
        &lab,
        "event.list",
        json!({"limit":50}),
        "read-the-events-01",
    );
    let events = events.await.is(200).json();
    let event = events["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["op"] == "page.save")
        .unwrap()["id"]
        .clone();
    refused(&lab, copies, "event.undo", &json!({"event_id":event})).await;
    lab.browser_op(&cookie, "page.save", &next).await.is(200);

    // An agent suggests, and the card waits for a person.
    let issue = lab.put_issue(owner, 1, "Rules", "workspace").await;
    let mut change = page(id, "2", HOUSE, "Never ask.");
    change["evidence"] = json!({"note":"Told twice","source_ref":format!("issue:{issue}")});
    let args = json!({"op":"page.save","input":change,"idempotency_key":"suggest-the-rules-01"});
    let (reply, error) = agent.tool(&lab, "/mcp", "zack_write", args).await;
    assert!(!error, "{reply}");
    assert_eq!(reply["data"]["kind"], "proposal", "{reply}");
    let text = "SELECT count(*) FROM pages WHERE workspace_id=$1 AND markdown='Ask nobody.'";
    assert_eq!(lab.count(text).await, 1);
}

#[tokio::test]
async fn a_session_keeps_the_rules_it_started_with() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let id = Id::new_v4();
    let save = |rev: &str, text: &str| page(id, rev, HOUSE, text);
    lab.browser_op(&cookie, "page.save", &save("0", "Ship on Friday."))
        .await
        .is(200);
    let version = json!({"protocolVersion":"2025-03-26"});
    let open = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":version});
    let start = async || {
        let reply = agent.mcp(&lab, "/mcp", open.clone()).await.is(200);
        let told = reply.json()["result"]["instructions"]
            .as_str()
            .unwrap()
            .to_owned();
        (reply.header("mcp-session-id").to_owned(), told)
    };
    let (session, told) = start().await;
    assert!(told.ends_with("Team rules\nShip on Friday."), "{told}");
    assert!(told.starts_with(&instructions(false)), "{told}");
    lab.browser_op(&cookie, "page.save", &save("1", "Ship on Monday."))
        .await
        .is(200);
    // The running one hears no other words, and the next one does.
    let call = json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
        "params":{"name":"zack_read","arguments":{"op":"prime"}}});
    let prime = async |session: &str| {
        let with = [("mcp-session-id", session)];
        let reply = agent.mcp_with(&lab, "/mcp", call.clone(), &with).await;
        let text = reply.is(200).json()["result"]["content"][0]["text"].clone();
        serde_json::from_str::<Value>(text.as_str().unwrap()).unwrap()["data"].clone()
    };
    let running = prime(&session).await;
    assert!(
        running["rules"]
            .as_str()
            .unwrap()
            .ends_with("Ship on Friday.")
    );
    assert!(!running.to_string().contains("Monday"), "{running}");
    let (next, told) = start().await;
    assert!(told.ends_with("Ship on Monday."), "{told}");
    assert!(
        prime(&next).await["rules"]
            .as_str()
            .unwrap()
            .ends_with("Ship on Monday.")
    );
}

#[tokio::test]
async fn nobody_writes_nothing_and_pays_nothing() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let version = json!({"protocolVersion":"2025-03-26"});
    let hello = agent.rpc(&lab, "/mcp", "initialize", version).await;
    assert_eq!(hello["result"]["instructions"], instructions(false));
    let args = json!({"op":"prime"});
    let (brief, _) = agent.tool(&lab, "/mcp", "zack_read", args).await;
    assert!(brief["data"].get("rules").is_none(), "{brief}");
}

/// A session that started without the rules would keep none for as long as it runs.
#[tokio::test]
async fn a_failed_read_of_the_rules_opens_no_session() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let rules = page(Id::new_v4(), "0", HOUSE, "Ship on Friday.");
    lab.browser_op(&cookie, "page.save", &rules).await.is(200);
    let version = json!({"protocolVersion":"2025-03-26"});
    let open = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":version});
    // No page of this workspace can be read. The other tests use the same table at the same time.
    let (ws, policy) = (lab.ws, format!("unread_{}", lab.ws.simple()));
    sqlx::query(&format!(
        "CREATE POLICY {policy} ON pages AS RESTRICTIVE USING (workspace_id<>'{ws}' OR 1/(length(slug)-length(slug))=1)"
    ))
    .execute(&lab.pool)
    .await
    .unwrap();
    let failed = agent.mcp(&lab, "/mcp", open.clone()).await;
    sqlx::query(&format!("DROP POLICY {policy} ON pages"))
        .execute(&lab.pool)
        .await
        .unwrap();
    let failed = failed.is(200);
    assert!(failed.header("mcp-session-id").is_empty());
    let error = failed.json()["error"].clone();
    assert_eq!(error["code"], -32603, "{error}");
    assert!(error["data"]["code"].is_string(), "{error}");
    // Asked again, it starts with them.
    let again = agent.mcp(&lab, "/mcp", open).await.is(200);
    assert!(!again.header("mcp-session-id").is_empty());
    let told = again.json()["result"]["instructions"].clone();
    assert!(
        told.as_str()
            .unwrap()
            .ends_with("Team rules\nShip on Friday."),
        "{told}"
    );
}
