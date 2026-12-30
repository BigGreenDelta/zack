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
}

/// Nothing is cut without a word. What is refused is short, however long the text was.
#[tokio::test]
async fn a_text_that_does_not_fit_is_refused_in_words() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let (_, _, app) = member(&lab, "noor").await;
    let fits = "ä".repeat(2000);
    let sent = op(&lab, &app, "feedback.send", report(&fits)).await;
    assert_eq!(sent.is(200).json()["data"]["body"]["question"], fits);
    // The second one fits as it is written and not with its markers, the last one only with them.
    let link = format!("https://{}", "a".repeat(2000));
    for text in ["ä".repeat(2001), "a@b ".repeat(400), link] {
        let refused = op(&lab, &app, "feedback.send", report(&text)).await;
        let error = refused.is(400).json()["error"].clone();
        assert_eq!(error["message"], zack_proto::feedback::TOO_LONG);
        assert_eq!(error["next_step"], zack_proto::feedback::SHORTER);
    }
    assert_eq!(inbox(&lab, &owner).await.len(), 1);
    // The largest that the server reads at all, and one that is made to be slow.
    let start = std::time::Instant::now();
    for (text, code) in [
        ("(".repeat(2_000), 400),
        ("(at".repeat(600), 200),
        ("(".repeat(4_000_000), 400),
        ("( ".repeat(5_000_000), 413),
    ] {
        op(&lab, &app, "feedback.send", report(&text))
            .await
            .is(code);
    }
    let took = start.elapsed();
    assert!(took.as_secs() < 10, "{took:?}");
}

/// Names that the server knows are refused, and only to those who can read them anyway.
#[tokio::test]
async fn a_name_that_the_sender_knows_is_refused_with_that_name() {
    let lab = Lab::new().await;
    lab.owner().await;
    let (noor, cookie, app) = member(&lab, "noor").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let (ben, _, _) = member(&lab, "ben").await;
    lab.human("Olga Moe-Ünal", "member").await;
    for (table, name, scope, by) in [
        ("contacts", "Dr. Mia Moe", "workspace", ben),
        ("contacts", "Moe", "workspace", ben),
        ("contacts", "Ana José", "workspace", ben),
        ("contacts", "Kim Private", "private", ben),
        ("contacts", "Lou Private", "private", noor),
        ("companies", "Moe & Partner Inc.", "workspace", ben),
        ("companies", "Hidden Labs", "private", ben),
        // As an import or another program left them.
        ("contacts", "Zoe\u{301} Moe", "workspace", ben),
        ("contacts", "Kim   van\u{a0}Moe", "workspace", ben),
        ("contacts", "Lea Moe\u{2010}Groß", "workspace", ben),
        (
            "companies",
            "Moe One Two Three Four Five Six Seven Eight Nine Ten Eleven Ltd",
            "workspace",
            ben,
        ),
    ] {
        let sql =
            format!("INSERT INTO {table}(workspace_id,creator_id,name,scope) VALUES($1,$2,$3,$4)");
        let new = sqlx::query(&sql)
            .bind(lab.ws)
            .bind(by)
            .bind(name)
            .bind(scope);
        new.execute(&lab.pool).await.unwrap();
    }
    let send = async |who: &Device, text: &str| op(&lab, who, "feedback.send", report(text)).await;
    for (text, name) in [
        ("The card of dr. mia  MOE is empty.", "Dr. Mia Moe"),
        ("It is (Dr. Mia\nMoe), again.", "Dr. Mia Moe"),
        ("Moe & Partner Inc. has no logo", "Moe & Partner Inc."),
        ("Ask olga moe-ünal's agent", "Olga Moe-Ünal"),
        ("ask Olga Moe-U\u{308}nal", "Olga Moe-Ünal"),
        ("ana jose\u{301} is gone", "Ana José"),
        ("Lou Private is gone", "Lou Private"),
        ("zo\u{e9} moe is gone", "Zoe\u{301} Moe"),
        ("Kim van Moe is gone", "Kim   van\u{a0}Moe"),
        ("lea moe-gross is gone", "Lea Moe\u{2010}Groß"),
        (
            "The logo of Moe & Partner Inc is gone",
            "Moe & Partner Inc.",
        ),
        (
            "At moe one two three four five six seven eight nine ten eleven ltd it hangs",
            "Moe One Two Three Four Five Six Seven Eight Nine Ten Eleven Ltd",
        ),
    ] {
        let refused = send(&app, text).await.is(400).json();
        let said = refused["error"]["message"].as_str().unwrap();
        let wanted =
            format!("The text has the name \"{name}\" in it. Leave it out and send again.");
        assert_eq!(said, wanted, "{text}");
    }
    // One word alone, a part of a longer word, and what somebody else keeps to themselves.
    for text in [
        "Moe jumps.",
        "Mia Moe jumps.",
        "Dr. Mia Moeller jumps.",
        "McDr. Mia Moe jumps.",
        "Kim Private jumps, and so does Hidden Labs.",
    ] {
        let sent = send(&app, text).await.is(200).json();
        assert_eq!(sent["data"]["body"]["question"], text);
    }
    // An agent without the grant does not read what its person keeps private, so it does not hear of it.
    send(&agent, "Lou Private is gone").await.is(200);
    send(&agent, "Dr. Mia Moe is gone").await.is(400);
    // With contacts switched off nobody reads them.
    lab.exec("INSERT INTO workspace_parts(workspace_id,id,off) VALUES($1,$1,'{contacts}') ON CONFLICT(workspace_id,id) DO UPDATE SET off='{contacts}'")
        .await;
    send(&app, "Dr. Mia Moe is gone").await.is(200);
    send(&app, "Olga Moe-Ünal is gone").await.is(400);
}

/// Sessions of one agent ask at the same moment. One of them brings the answer.
#[tokio::test]
async fn an_answer_is_told_by_one_call_of_many() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    for round in 0..5 {
        let sent = op(&lab, &agent, "feedback.send", report("It flickers.")).await;
        let id = sent.is(200).json()["data"]["id"].clone();
        let answer =
            json!({ "id": id, "expected": "1", "reply": { "type": "answer", "text": "Fixed" } });
        op(&lab, &owner, "request.answer", answer).await.is(200);
        let all = futures_util::future::join_all((0..8).map(|_| prime(&lab, &agent))).await;
        let told = all.iter().filter(|b| b.contains("ANSWERED feedback"));
        assert_eq!(told.count(), 1, "round {round}: {all:?}");
    }
}

/// Only a program that shows the lines takes an answer. The app and a session that starts ask for the
/// rules alone, and throw everything else away.
#[tokio::test]
async fn a_brief_without_lines_takes_no_answer() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let until = Utc::now() + chrono::TimeDelta::hours(1);
    let ask = json!({ "id": Id::new_v4(), "to": mara, "question": "Proceed?",
        "options": ["Yes", "No"], "deadline": until });
    let ask = op(&lab, &agent, "request.ask", ask).await.is(200).json()["data"]["id"].clone();
    let yes = json!({ "id": ask, "expected": "1", "reply": { "type": "answer", "text": "Yes" } });
    op(&lab, &owner, "request.answer", yes).await.is(200);
    let answered = async || {
        let sent = op(&lab, &agent, "feedback.send", report("It flickers.")).await;
        let id = sent.is(200).json()["data"]["id"].clone();
        let answer =
            json!({ "id": id, "expected": "1", "reply": { "type": "answer", "text": "Fixed" } });
        op(&lab, &owner, "request.answer", answer).await.is(200);
        id.as_str().unwrap().to_owned()
    };
    let brief = async |input: Value| {
        let brief = op(&lab, &agent, "prime", input).await.is(200).json()["data"].clone();
        serde_json::from_value::<zack_proto::PrimeOutput>(brief.clone()).unwrap();
        brief
    };
    let id = answered().await;
    let plain = brief(json!({})).await;
    assert!(plain.get("lines").is_none(), "{plain}");
    let unread = plain["unread"].as_array().unwrap();
    assert!(unread.contains(&ask) && unread.contains(&json!(id)));
    assert_eq!(brief(json!({ "rules": true })).await, plain);

    // The command asks for them, and the rest is as it was.
    let line = json!([format!("ANSWERED feedback {id} \"Fixed\"")]);
    let mut told = brief(json!({ "rules": true, "feedback": true })).await;
    assert_eq!(told.as_object_mut().unwrap().remove("lines"), Some(line));
    assert_eq!(told, plain);
    let again = brief(json!({ "rules": true, "feedback": true })).await;
    assert_eq!(again, plain);

    // `zack prime --since last` of 1.1.1.
    let since = json!({ "rules": true, "since": plain["through"] });
    let id = answered().await;
    let told = brief(since.clone()).await;
    let line = json!([format!("ANSWERED feedback {id} \"Fixed\"")]);
    assert_eq!(told["lines"], line);
    assert!(brief(since).await.get("lines").is_none());
}

/// The longest answers next to full previews. The brief stays small, and it comes at all.
#[tokio::test]
async fn long_answers_take_their_place_from_the_previews() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let first = op(&lab, &agent, "prime", json!({})).await.is(200).json();
    let me = first["data"]["actor"].clone();
    let until = Utc::now() + chrono::TimeDelta::hours(1);
    for n in 0..8 {
        let ask = json!({ "id": Id::new_v4(), "to": mara, "question": format!("Proceed {n}?"),
            "options": ["Yes", "No"], "deadline": until });
        let ask = op(&lab, &agent, "request.ask", ask).await.is(200).json()["data"]["id"].clone();
        let yes =
            json!({ "id": ask, "expected": "1", "reply": { "type": "answer", "text": "Yes" } });
        op(&lab, &owner, "request.answer", yes).await.is(200);
        let issue = json!({ "id": Id::new_v4(), "mode": "commit",
            "fields": { "title": format!("Issue {n}"), "assignee": me } });
        op(&lab, &owner, "issue.create", issue).await.is(200);
    }
    let long = "\u{4e2d}".repeat(60);
    for _ in 0..2 {
        let sent = op(&lab, &agent, "feedback.send", report("It flickers.")).await;
        let id = sent.is(200).json()["data"]["id"].clone();
        let answer =
            json!({ "id": id, "expected": "1", "reply": { "type": "answer", "text": long } });
        op(&lab, &owner, "request.answer", answer).await.is(200);
    }
    // The first call takes the answers, so only what it brings shows whether they had room.
    let input = json!({ "rules": true, "feedback": true, "since": first["data"]["through"] });
    let told = op(&lab, &agent, "prime", input.clone())
        .await
        .is(200)
        .json()["data"]
        .clone();
    assert!(
        told.to_string().len() < zack_core::sync::BRIEF_BYTES,
        "{told}"
    );
    assert_eq!(told["lines"].as_array().unwrap().len(), 2, "{told}");
    assert_eq!(told["more"], true);
    for list in ["open", "unread", "changes"] {
        assert!(!told[list].as_array().unwrap().is_empty(), "{list}: {told}");
    }
    // Without them the previews are whole again.
    let next = op(&lab, &agent, "prime", input).await.is(200).json()["data"].clone();
    assert_eq!(next["open"].as_array().unwrap().len(), 8, "{next}");
    assert_eq!(next["unread"].as_array().unwrap().len(), 8, "{next}");
}

/// A refusal quotes a name that the sender can read. A connection that may not read hears none.
#[tokio::test]
async fn feedback_takes_a_connection_that_reads_and_writes() {
    let lab = Lab::new().await;
    lab.owner().await;
    let (_, _, app) = member(&lab, "noor").await;
    lab.human("Olga Moe", "member").await;
    let text = "Olga Moe is gone";
    for (scopes, status) in [("{write}", 403), ("{read}", 403), ("{read,write}", 400)] {
        lab.exec(&format!(
            "UPDATE connections SET scopes='{scopes}' WHERE workspace_id=$1"
        ))
        .await;
        let refused = op(&lab, &app, "feedback.send", report(text)).await;
        let body = &refused.is(status).body;
        assert_eq!(body.contains("Olga"), status == 400, "{scopes}: {body}");
    }
}

/// While no owner is there, it is the first admin, whoever wrote it.
#[tokio::test]
async fn without_an_owner_the_first_admin_gets_every_report() {
    let lab = Lab::new().await;
    lab.owner().await;
    let (ada, _, first) = member(&lab, "ada").await;
    let (_, _, second) = member(&lab, "ben").await;
    lab.exec("UPDATE actors SET role='member' WHERE workspace_id=$1 AND name='mara'")
        .await;
    lab.exec("UPDATE actors SET role='admin' WHERE workspace_id=$1 AND name IN ('ada','ben')")
        .await;
    for who in [&first, &second] {
        let sent = op(&lab, who, "feedback.send", report("It flickers.")).await;
        assert_eq!(sent.is(200).json()["data"]["to"], json!(ada));
    }
}

/// Nothing goes to a person whose name was not on screen.
#[tokio::test]
async fn a_report_goes_to_whoever_was_shown_or_nowhere() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let (_, _, app) = member(&lab, "noor").await;
    let shown = async || {
        app.read(&lab, zack_proto::feedback::PATH)
            .await
            .is(200)
            .json()
    };
    let info = shown().await;
    assert_eq!((&info["to"], &info["name"]), (&json!(mara), &json!("mara")));
    let mut input = report("It flickers.");
    input["to"] = info["to"].clone();
    // The owner leaves while the dialog is open, and the only one left is an admin.
    let (ada, _, _) = member(&lab, "ada").await;
    lab.exec("UPDATE actors SET role='admin' WHERE workspace_id=$1 AND name='ada'")
        .await;
    lab.exec("UPDATE actors SET role='member' WHERE workspace_id=$1 AND name='mara'")
        .await;
    let refused = op(&lab, &app, "feedback.send", input.clone()).await;
    let error = refused.is(409).json()["error"].clone();
    assert_eq!(error["code"], "target_mismatch");
    assert_eq!(
        error["message"],
        "Reports go to ada now. Look at it again and send it."
    );
    assert!(inbox(&lab, &owner).await.is_empty());
    let info = shown().await;
    assert_eq!((&info["to"], &info["name"]), (&json!(ada), &json!("ada")));
    input["to"] = info["to"].clone();
    let sent = op(&lab, &app, "feedback.send", input).await.is(200).json();
    assert_eq!(sent["data"]["to"], json!(ada));
    // An agent can leave it out.
    let sent = op(&lab, &app, "feedback.send", report("Again")).await;
    assert_eq!(sent.is(200).json()["data"]["to"], json!(ada));
}

/// The mail of the morning goes through somebody else's server.
#[tokio::test]
async fn feedback_is_in_no_mail_not_even_as_a_number() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let (_, _, app) = member(&lab, "noor").await;
    lab.exec("UPDATE actors SET digest=true WHERE workspace_id=$1 AND name='mara'")
        .await;
    op(&lab, &app, "feedback.send", report("It flickers."))
        .await
        .is(200);
    assert_eq!(inbox(&lab, &owner).await.len(), 1);
    let mail = async || {
        lab.exec("UPDATE actors SET digest_day=NULL WHERE workspace_id=$1")
            .await;
        let mail = zack_server::html::digest::today(&lab.core, lab.ws, mara).await;
        mail.unwrap()
    };
    assert!(mail().await.is_none());
    let until = Utc::now() + chrono::TimeDelta::hours(1);
    let ask = json!({ "id": Id::new_v4(), "to": mara, "question": "Proceed?",
        "options": ["Yes", "No"], "deadline": until });
    op(&lab, &agent, "request.ask", ask).await.is(200);
    let mail = format!("{:?}", mail().await.expect("a question").subject);
    assert!(mail.contains('1') && !mail.contains('2'), "{mail}");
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
        // It is the first day, so a whole one is left. No client tries again before that.
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("Try again in 24 h.")
        );
        assert!(error["retry_after_ms"].as_u64().unwrap() > 23 * 3_600_000);
    }
    lab.exec("UPDATE requests SET created_at=created_at-interval '20 hours' WHERE workspace_id=$1")
        .await;
    let refused = op(&lab, &app, "feedback.send", report("One more")).await;
    let said = refused.is(429).json()["error"]["message"].to_string();
    assert!(said.contains("Try again in 4 h."), "{said}");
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
    assert_eq!(
        (&info["name"], &info["you"]),
        (&json!("mara"), &json!(false))
    );
    assert_eq!(info["server"]["version"], env!("CARGO_PKG_VERSION"));
    let recent = info["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 1, "{info}");
    assert_eq!(recent[0]["op"], "issue.get");
    assert_eq!(recent[0]["outcome"], "not_found");
    // Of several owners it is one who did not write it.
    let own = owner.read(&lab, path).await.is(200).json();
    assert_eq!((&own["name"], &own["you"]), (&json!("mara"), &json!(true)));
    lab.human("olga", "owner").await;
    let own = owner.read(&lab, path).await.is(200).json();
    assert_eq!((&own["name"], &own["you"]), (&json!("olga"), &json!(false)));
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
