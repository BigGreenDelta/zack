//! A report about Zack goes to whoever looks after the server, holds nothing private, and its answer
//! comes back once.
use super::*;

async fn op(lab: &Lab, who: &Device, name: &str, input: Value) -> Res {
    let key = format!("feedback-{}", Id::new_v4());
    who.op(lab, name, input, &key).await
}
fn report(text: &str) -> Value {
    json!({ "id": Id::new_v4(), "kind": "bug", "text": text, "agreed": true })
}
async fn inbox(lab: &Lab, who: &Device) -> Vec<Value> {
    let list = op(lab, who, "inbox.list", json!({})).await.is(200).json();
    list["data"]["items"].as_array().unwrap().clone()
}
/// The lines that `prime` begins a session with.
async fn prime(lab: &Lab, who: &Device) -> String {
    let brief = op(lab, who, "prime", json!({ "lines": true })).await;
    brief.is(200).json()["data"]["lines"].to_string()
}
async fn member(lab: &Lab, name: &str) -> (Id, String, Device) {
    let (id, email) = lab.human(name, "member").await;
    let cookie = lab.sign_in(&email).await;
    let app = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    (id, cookie, app)
}

#[tokio::test]
async fn a_report_goes_to_the_owner_and_its_answer_comes_back_once() {
    let lab = Lab::new().await;
    let (mara, mara_cookie) = lab.owner().await;
    let owner = lab.connect(&mara_cookie, "Zack for Mac", "zack-app").await;
    let (noor, noor_cookie, app) = member(&lab, "noor").await;
    let agent = lab.connect(&noor_cookie, "Codex", "zack-cli").await;
    let (_, admin_cookie, stranger) = member(&lab, "ben").await;
    let stranger_agent = lab.connect(&admin_cookie, "Codex", "zack-cli").await;
    lab.exec("UPDATE actors SET role='admin' WHERE workspace_id=$1 AND name='ben'")
        .await;

    // Without the yes of its person nothing goes.
    let mut early = report("The board flickers.");
    early.as_object_mut().unwrap().remove("agreed");
    let refused = op(&lab, &agent, "feedback.send", early)
        .await
        .is(400)
        .json();
    let said = refused["error"]["message"].as_str().unwrap();
    assert_eq!(said, "Your person has to agree to this text first.");
    assert!(inbox(&lab, &owner).await.is_empty());

    let text = "The board flickers after issue.update.";
    let input = report(text);
    let sent = agent.op(&lab, "feedback.send", input.clone(), "feedback-only-once");
    let sent = sent.await.is(200).json()["data"].clone();
    assert_eq!(
        (&sent["to"], &sent["state"]),
        (&json!(mara), &json!("pending"))
    );
    // The same write again, as after a lost reply, and a second one with the same id.
    let again = agent.op(&lab, "feedback.send", input.clone(), "feedback-only-once");
    assert_eq!(again.await.is(200).json()["data"]["id"], sent["id"]);
    op(&lab, &agent, "feedback.send", input).await.is(400);
    let cards = inbox(&lab, &owner).await;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["summary"], text);
    assert!(cards[0]["waiting"].is_null());

    // Nobody else finds it, not even an admin, and nobody but the owner answers it.
    let one = json!({ "id": sent["id"] });
    for who in [&stranger, &stranger_agent] {
        let found = op(&lab, who, "request.list", one.clone()).await.is(200);
        assert_eq!(found.json()["data"]["items"], json!([]));
        let all = op(&lab, who, "request.list", json!({})).await.is(200);
        assert!(!all.body.contains("flickers"));
        let events = op(&lab, who, "event.list", json!({})).await.is(200);
        assert!(!events.body.contains(sent["id"].as_str().unwrap()));
    }
    let answer = |text: &str| json!({ "id": sent["id"], "expected": "1", "reply": { "type": "answer", "text": text } });
    for (who, code) in [(&stranger, 404), (&app, 403), (&agent, 403)] {
        op(&lab, who, "request.answer", answer("No")).await.is(code);
    }
    // The person of the agent reads what went out in their name.
    let own = op(&lab, &app, "request.list", one.clone()).await.is(200);
    assert_eq!(own.json()["data"]["items"][0]["body"]["question"], text);

    assert!(!prime(&lab, &agent).await.contains("ANSWERED"));
    op(&lab, &owner, "request.answer", answer("Fixed in 1.1.1."))
        .await
        .is(200);
    assert!(inbox(&lab, &owner).await.is_empty());
    let cards = inbox(&lab, &app).await;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["summary"], "Fixed in 1.1.1.");
    assert_eq!(cards[0]["changes"][0]["after"], text);
    assert_eq!(cards[0]["requester"], json!(mara));
    // Read is gone, and whoever answered hears nothing of that.
    let seen = json!({ "id": cards[0]["id"], "expected": "1", "reason": "Seen" });
    op(&lab, &app, "request.stop", seen).await.is(200);
    assert!(inbox(&lab, &app).await.is_empty());
    assert!(inbox(&lab, &owner).await.is_empty());

    // The agent hears it once. Another agent of the same person did not ask.
    let other = lab.connect(&noor_cookie, "Claude", "zack-cli").await;
    assert!(!prime(&lab, &other).await.contains("ANSWERED"));
    let line = format!("ANSWERED feedback {}", sent["id"].as_str().unwrap());
    let brief = prime(&lab, &agent).await;
    assert!(
        brief.contains(&line) && brief.contains("Fixed in 1.1.1."),
        "{brief}"
    );
    assert!(!prime(&lab, &agent).await.contains("ANSWERED"));
    let whole = op(&lab, &agent, "request.list", one).await.is(200).json();
    assert_eq!(
        whole["data"]["items"][0]["outcome"]["text"],
        "Fixed in 1.1.1."
    );
    let _ = noor;
}

#[tokio::test]
async fn nothing_private_is_stored_or_shown() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab
        .connect(&cookie, "Maras private laptop", "zack-app")
        .await;
    let (_, _, app) = member(&lab, "noor").await;
    let text = "Ask noor (at) example.test, password: hunter2, see /home/noor/Dr Moe/x.pdf \
        and https://crm.example.test/moe, call +49 170 1234567. Bearer abcd1234efgh5678.";
    let mut input = report(text);
    input["about"] = json!({ "surface": "app", "version": "1.1.0", "commit": "/home/noor",
        "os": "noors-laptop", "arch": "x86_64", "client": "noor",
        "recent": [{ "op": "issue.get", "outcome": "not_found", "at": "2026-12-30T12:03:11Z" },
            { "op": "noor.moe", "outcome": "ok", "at": "2026-12-30T12:03:12Z" },
            { "op": "issue.get", "outcome": "Dr Moe", "at": "2026-12-30T12:03:13Z" }] });
    op(&lab, &app, "feedback.send", input).await.is(200);
    let stored: Value = sqlx::query_scalar(
        "SELECT to_jsonb(r) FROM requests r WHERE workspace_id=$1 AND body->>'feedback'='bug'",
    )
    .bind(lab.ws)
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    let detail = stored["body"]["detail"].as_str().unwrap();
    let server = format!("Server {}", env!("CARGO_PKG_VERSION"));
    let shown = format!("App 1.1.0\n{server}\n2026-12-30 12:03:11 UTC  issue.get  not_found");
    assert_eq!(detail, shown);
    let card = inbox(&lab, &owner).await[0].to_string();
    for text in [stored.to_string(), card] {
        let text = text.to_lowercase();
        for private in [
            "noor",
            "moe",
            "hunter2",
            "example.test",
            "1234567",
            "abcd1234",
            "laptop",
        ] {
            assert!(!text.contains(private), "{private}: {text}");
        }
    }
    // What is only private leaves nothing to send.
    let nothing = op(&lab, &app, "feedback.send", report(" \u{200b}?! ")).await;
    nothing.is(400);
    let long = op(&lab, &app, "feedback.send", report(&"a ".repeat(1001))).await;
    long.is(400);
}

#[tokio::test]
async fn an_agent_over_http_sends_its_last_calls_by_name() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-03-26", "capabilities": {},
        "clientInfo": { "name": "claude-code", "version": "2" } } });
    let hello = agent.mcp(&lab, "/mcp", hello).await.is(200);
    let session = hello.header("mcp-session-id").to_owned();
    let call = async |tool: &str, arguments: Value| {
        let body = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments } });
        let with = [("mcp-session-id", &*session)];
        let reply = agent.mcp_with(&lab, "/mcp", body, &with).await.is(200);
        reply.json()["result"].clone()
    };
    call(
        "zack_read",
        json!({ "op": "search", "input": { "query": "Dr Moe" } }),
    )
    .await;
    call(
        "zack_read",
        json!({ "op": "issue.get", "input": { "ref": "Z-999" } }),
    )
    .await;
    call("zack_read", json!({ "op": "moe.secret", "input": {} })).await;
    call(
        "zack_write",
        json!({ "op": "issue.update", "input": { "moe": 1 },
        "idempotency_key": "feedback-0000000001" }),
    )
    .await;
    let input = json!({ "id": Id::new_v4(), "kind": "idea", "text": "Say which field is wrong.",
        "agreed": true, "about": { "surface": "app", "client": "cursor" } });
    let sent = json!({ "op": "feedback.send", "input": input,
        "idempotency_key": "feedback-0000000002" });
    let sent = call("zack_write", sent).await;
    assert_eq!(sent["isError"], false, "{sent}");
    let card = inbox(&lab, &owner).await[0].clone();
    let detail = card["changes"][0]["after"].as_str().unwrap().to_owned();
    let mut lines = detail.lines();
    assert_eq!(lines.next(), Some("MCP, Claude Code"));
    assert!(lines.next().unwrap().starts_with("Server 1."));
    let steps: Vec<&str> = lines.map(|l| l.split_once("UTC  ").unwrap().1).collect();
    assert_eq!(
        steps,
        [
            "issue.update  invalid_input",
            "issue.get  not_found",
            "search  ok"
        ]
    );
}

#[tokio::test]
async fn one_person_sends_twenty_a_day() {
    let lab = Lab::new().await;
    lab.owner().await;
    let (_, cookie, app) = member(&lab, "noor").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    for n in 0..20 {
        let who = if n % 2 == 0 { &app } else { &agent };
        op(&lab, who, "feedback.send", report(&format!("Number {n}")))
            .await
            .is(200);
    }
    for who in [&app, &agent] {
        let refused = op(&lab, who, "feedback.send", report("One more")).await;
        let error = refused.is(429).json()["error"].clone();
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("20 reports a day")
        );
        assert!(error["next_step"].as_str().unwrap().contains("tomorrow"));
    }
    // Somebody else still can.
    let (_, _, ben) = member(&lab, "ben").await;
    op(&lab, &ben, "feedback.send", report("Hello"))
        .await
        .is(200);
    lab.exec("UPDATE requests SET created_at=created_at-interval '25 hours' WHERE workspace_id=$1")
        .await;
    op(&lab, &app, "feedback.send", report("The next day"))
        .await
        .is(200);
}

#[tokio::test]
async fn before_sending_the_server_says_who_gets_it_and_what_goes_along() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let (_, _, app) = member(&lab, "noor").await;
    let path = zack_proto::feedback::PATH;
    op(&lab, &app, "issue.get", json!({ "ref": "Z-999" }))
        .await
        .is(404);
    let info = app.read(&lab, path).await.is(200).json();
    assert_eq!((&info["to"], &info["you"]), (&json!("mara"), &json!(false)));
    assert_eq!(info["server"]["version"], env!("CARGO_PKG_VERSION"));
    let recent = info["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 1, "{info}");
    assert_eq!(recent[0]["op"], "issue.get");
    assert_eq!(recent[0]["outcome"], "not_found");
    // Of several owners it is one who did not write it.
    let own = owner.read(&lab, path).await.is(200).json();
    assert_eq!((&own["to"], &own["you"]), (&json!("mara"), &json!(true)));
    lab.human("olga", "owner").await;
    let own = owner.read(&lab, path).await.is(200).json();
    assert_eq!((&own["to"], &own["you"]), (&json!("olga"), &json!(false)));
    lab.get(path, "").await.is(401);
}

/// 1.1.0 stops at a field that it does not know. For it a report is a notice.
#[tokio::test]
async fn an_older_app_shows_a_report_as_a_notice() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let (_, _, app) = member(&lab, "noor").await;
    op(&lab, &app, "feedback.send", report("It flickers."))
        .await
        .is(200);
    let body = async |known: &str| {
        let list = owner.op_knowing(
            &lab,
            "request.list",
            json!({}),
            "feedback-0000000003",
            known,
        );
        list.await.is(200).json()["data"]["items"][0]["body"].clone()
    };
    let old = body("key-call,2026-12,contact-details,crm").await;
    assert!(
        old.get("feedback").is_none() && old["notice"] == true,
        "{old}"
    );
    assert_eq!(old["question"], "It flickers.");
    assert_eq!(body(&zack_proto::knows()).await["feedback"], "bug");
}

/// The owner can turn on “Require my approval” for an agent. It still tells about a problem.
#[tokio::test]
async fn an_agent_behind_the_switch_can_send_one() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    lab.exec(
        "UPDATE actors SET policy='{\"commit\":false}' WHERE workspace_id=$1 AND kind='agent'",
    )
    .await;
    let sent = op(&lab, &agent, "feedback.send", report("It flickers.")).await;
    let id = sent.is(200).json()["data"]["id"].clone();
    // The answer to one's own report is not told to the one who gave it.
    let answer =
        json!({ "id": id, "expected": "1", "reply": { "type": "answer", "text": "Fixed" } });
    op(&lab, &owner, "request.answer", answer).await.is(200);
    assert!(inbox(&lab, &owner).await.is_empty());
    assert!(prime(&lab, &agent).await.contains("ANSWERED feedback"));
}

/// An owner without the app at hand reads a report in the browser and writes back there.
#[tokio::test]
async fn the_owner_answers_in_the_browser_too() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let (_, _, app) = member(&lab, "noor").await;
    let sent = op(&lab, &app, "feedback.send", report("It flickers.")).await;
    let id = sent.is(200).json()["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/approve/{id}");
    let page = lab.get(&path, &cookie).await.is(200);
    assert!(page.body.contains("reports a bug in Zack") && page.body.contains("It flickers."));
    assert!(page.body.contains("<p class=\"exact\">Server "));
    let (csrf, rev, by) = (page.hidden("csrf"), page.hidden("rev"), page.hidden("by"));
    let press = |answer: &'static str| {
        let fields = [
            ("csrf", &*csrf),
            ("rev", &*rev),
            ("by", &*by),
            ("action", "answer"),
            ("answer", answer),
        ];
        let (lab, path, cookie) = (&lab, &path, &cookie);
        async move { lab.submit(path, cookie, &fields).await }
    };
    press(" ").await.is(400);
    press("Fixed in 1.1.1.").await.is(303);
    let page = lab.get(&path, &cookie).await.is(200);
    assert!(page.body.contains("Fixed in 1.1.1.") && !page.body.contains("<textarea"));

    // The answer itself takes no reply. It is only put away.
    let card = inbox(&lab, &app).await[0]["id"].clone();
    let noor = lab.sign_in("noor@example.test").await;
    let path = format!("/approve/{}", card.as_str().unwrap());
    let page = lab.get(&path, &noor).await.is(200);
    assert!(page.body.contains("answered your feedback") && page.body.contains("Fixed in 1.1.1."));
    assert!(page.body.contains("value=\"seen\""));
    assert!(!page.body.contains("<textarea"));
}
