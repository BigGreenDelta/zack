//! What an agent may do that somebody connected like everybody else does: device code, consent
//! page, no grant from an operator.
use super::*;

struct Desk {
    lab: Lab,
    owner: Id,
    cookie: String,
    /// The owner's own installation.
    person: Device,
    agent: Device,
    project: Id,
}
fn key() -> String {
    format!("rights-{}", Id::new_v4())
}
impl Desk {
    async fn new() -> Self {
        let lab = Lab::new().await;
        let (owner, cookie) = lab.owner().await;
        let person = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
        let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
        let desk = Self {
            lab,
            owner,
            cookie,
            person,
            agent,
            project: Id::new_v4(),
        };
        desk.ok(
            &desk.person,
            "project.save",
            project(desk.project, "0", "Checkout"),
        )
        .await;
        desk
    }
    async fn op(&self, who: &Device, name: &str, input: Value) -> Res {
        who.op(&self.lab, name, input, &key()).await
    }
    async fn ok(&self, who: &Device, name: &str, input: Value) -> Value {
        self.op(who, name, input).await.is(200).json()["data"].clone()
    }
    /// The card that a write turned into.
    async fn staged(&self, who: &Device, name: &str, input: Value) -> Value {
        self.op(who, name, input).await.is(202).json()["data"].clone()
    }
    async fn refused(&self, who: &Device, status: u16, name: &str, input: Value) -> Value {
        self.op(who, name, input).await.is(status).json()["error"].clone()
    }
    async fn issue(&self, who: &Device, title: &str) -> Value {
        let fields = json!({ "title": title, "project": self.project });
        let input = json!({ "id": Id::new_v4(), "mode": "commit", "fields": fields });
        self.ok(who, "issue.create", input).await["value"].clone()
    }
    async fn assign(&self, who: &Device, issue: &Value, to: Id) -> Value {
        let input =
            json!({ "id": issue["id"], "expected": issue["rev"], "patch": { "assignee": to } });
        self.ok(who, "issue.update", input).await["value"].clone()
    }
}
fn project(id: Id, expected: &str, name: &str) -> Value {
    json!({ "id": id, "expected": expected, "name": name, "slug": name.to_lowercase(), "tier": "firma",
        "health": "unknown", "archived": false })
}
fn moved(issue: &Value, status: &str, evidence: Option<Value>) -> Value {
    let mut input = json!({ "id": issue["id"], "expected": issue["rev"], "status": status });
    if let Some(evidence) = evidence {
        input["evidence"] = evidence;
    }
    input
}
fn cites(source: &Value) -> Value {
    json!({ "note": "Seen while working", "source_ref": format!("issue:{}", source["id"].as_str().unwrap()) })
}

#[tokio::test]
async fn a_connected_agent_does_its_own_work() {
    let desk = Desk::new().await;
    let agent = &desk.agent;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let task = desk.issue(&desk.person, "Button wording").await;

    // It finishes what is assigned to it, with a proof.
    let task = desk.assign(&desk.person, &task, agent.id("actor_id")).await;
    let done = desk
        .ok(
            agent,
            "issue.transition",
            moved(&task, "done", Some(cites(&source))),
        )
        .await;
    assert_eq!(done["status"], "done");
    // It creates issues, not drafts that vanish after a week.
    let found = desk.issue(agent, "Found a bug while working").await;
    assert_eq!(found["creator"], agent.id("actor_id").to_string());
}

impl Desk {
    /// Another member of the workspace, with an agent of their own.
    async fn colleague(&self) -> (Id, String, Device, Device) {
        let (id, email) = self.lab.human("noor", "member").await;
        let cookie = self.lab.sign_in(&email).await;
        let person = self.lab.connect(&cookie, "Zack for Mac", "zack-app").await;
        let agent = self.lab.connect(&cookie, "Codex", "zack-cli").await;
        (id, cookie, person, agent)
    }
    async fn status(&self, issue: &Value) -> String {
        sqlx::query_scalar("SELECT status FROM issues WHERE id=$1::uuid")
            .bind(issue["id"].as_str().unwrap())
            .fetch_one(&self.lab.pool)
            .await
            .unwrap()
    }
    /// The newest event of an operation on an issue, and who did it.
    async fn event(&self, issue: &Value, op: &str) -> (Id, Id, Id) {
        sqlx::query_as(
            "SELECT id,actor_id,connection_id FROM audit_events WHERE $1=ANY(subjects) AND op=$2
             ORDER BY sync_seq DESC LIMIT 1",
        )
        .bind(format!("issue:{}", issue["id"].as_str().unwrap()))
        .bind(op)
        .fetch_one(&self.lab.pool)
        .await
        .unwrap()
    }
    async fn undo(&self, who: &Device, event: Id) -> Res {
        self.op(who, "event.undo", json!({ "event_id": event }))
            .await
    }
    async fn decide(&self, who: &Device, card: &Value, decision: &str) -> Res {
        let input = json!({ "id": card["id"], "expected": card["rev"], "decision": decision });
        self.op(who, "proposal.resolve", input).await
    }
    async fn comment(&self, who: &Device, issue: &Value, text: &str) -> Value {
        let id = Id::new_v4();
        let input = json!({ "id": id, "issue": issue["id"], "body": text });
        self.ok(who, "issue.comment", input).await;
        json!({ "note": text, "source_ref": format!("comment:{id}") })
    }
    async fn proof(&self, issue: &Value) -> Value {
        let input = json!({ "ref": format!("issue:{}", issue["id"].as_str().unwrap()) });
        self.ok(&self.person, "issue.get", input).await["proof"].clone()
    }
    async fn page(&self, issue: &Value) -> String {
        let path = format!("/issues/{}", issue["id"].as_str().unwrap());
        self.lab.get(&path, &self.cookie).await.is(200).body
    }
    /// Uses the switch on the page of this person.
    async fn switch(&self, cookie: &str, agent: Id, action: &str) -> Res {
        let csrf = self.lab.get("/agents", cookie).await.is(200).hidden("csrf");
        let agent = agent.to_string();
        let fields = [
            ("csrf", csrf.as_str()),
            ("agent", &agent),
            ("action", action),
        ];
        self.lab.submit("/agents", cookie, &fields).await
    }
}

#[tokio::test]
async fn a_person_can_take_back_what_an_agent_did_alone() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let task = desk.issue(&desk.person, "Button wording").await;
    let task = desk.assign(&desk.person, &task, me).await;
    desk.ok(
        agent,
        "issue.transition",
        moved(&task, "done", Some(cites(&source))),
    )
    .await;
    let (event, by, connection) = desk.event(&task, "issue.transition").await;
    assert_eq!((by, connection), (me, agent.id("connection_id")));
    desk.undo(&desk.person, event).await.is(200);
    assert_eq!(desk.status(&task).await, "triage");

    let found = desk.issue(agent, "Found a bug while working").await;
    let (event, by, _) = desk.event(&found, "issue.create").await;
    assert_eq!(by, me);
    desk.undo(&desk.person, event).await.is(200);
    let input = json!({ "ref": format!("issue:{}", found["id"].as_str().unwrap()) });
    desk.refused(&desk.person, 404, "issue.get", input).await;
}

#[tokio::test]
async fn an_agent_finishes_only_what_is_its_own() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let task = desk.issue(&desk.person, "Button wording").await;
    let done = |issue: &Value| moved(issue, "done", Some(cites(&source)));
    // Nobody gave it this one.
    let error = desk
        .refused(agent, 403, "issue.transition", done(&task))
        .await;
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("assigned to it"),
        "{error}"
    );
    // Another agent of the same person holds this one.
    let task = desk.assign(&desk.person, &task, me).await;
    let second = desk
        .lab
        .connect(&desk.cookie, "Claude Code", "zack-cli")
        .await;
    desk.refused(&second, 403, "issue.transition", done(&task))
        .await;

    // The issue is no proof of itself, and neither is no proof at all.
    for evidence in [None, Some(cites(&task))] {
        let error = desk
            .refused(
                agent,
                400,
                "issue.transition",
                moved(&task, "done", evidence),
            )
            .await;
        assert!(
            error["next_step"].as_str().unwrap().contains("comment"),
            "{error}"
        );
    }
    let number = json!({ "note": "Done", "source_ref": format!("Z-{}", task["number"]) });
    desk.refused(
        agent,
        400,
        "issue.transition",
        moved(&task, "done", Some(number.clone())),
    )
    .await;
    desk.refused(
        agent,
        400,
        "issue.transition",
        moved(&task, "in_review", Some(number)),
    )
    .await;

    // A colleague's issue becomes a question to them before the agent may finish it.
    let (noor, _, theirs, _) = desk.colleague().await;
    let other = desk.issue(&theirs, "Invoice layout").await;
    let other = desk.assign(&theirs, &other, noor).await;
    let mut take =
        json!({ "id": other["id"], "expected": other["rev"], "patch": { "assignee": me } });
    take["evidence"] = cites(&source);
    let card = desk.staged(agent, "issue.update", take).await;
    assert_eq!(card["recipient"], noor.to_string());
    desk.refused(agent, 403, "issue.transition", done(&other))
        .await;
    assert_eq!(desk.status(&other).await, "triage");
}

#[tokio::test]
async fn a_required_review_stays_with_a_person() {
    let desk = Desk::new().await;
    let agent = &desk.agent;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let task = desk.issue(&desk.person, "Refund flow").await;
    let task = desk.assign(&desk.person, &task, agent.id("actor_id")).await;
    // No operation sets this rule yet.
    desk.lab
        .exec(
            "UPDATE issues SET review_required=true WHERE workspace_id=$1 AND title='Refund flow'",
        )
        .await;
    desk.refused(agent, 400, "issue.transition", moved(&task, "done", None))
        .await;
    let handed = desk
        .ok(
            agent,
            "issue.transition",
            moved(&task, "done", Some(cites(&source))),
        )
        .await;
    assert_eq!(handed["status"], "in_review");
    assert_eq!(desk.proof(&task).await["by"], "agent");
    // It cannot be its own reviewer.
    let again = moved(&handed, "done", Some(cites(&source)));
    assert_ne!(desk.op(agent, "issue.transition", again).await.status, 200);
    assert_eq!(desk.status(&task).await, "in_review");

    desk.ok(
        &desk.person,
        "issue.transition",
        moved(&handed, "done", None),
    )
    .await;
    assert_eq!(desk.proof(&task).await["by"], "person");
}

#[tokio::test]
async fn an_agent_gives_up_only_its_own_work() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    // What a person made ends only when they agree, even if the agent holds it.
    let task = desk.issue(&desk.person, "Button wording").await;
    let task = desk.assign(&desk.person, &task, me).await;
    let error = desk
        .refused(
            agent,
            400,
            "issue.transition",
            moved(&task, "canceled", None),
        )
        .await;
    assert!(
        error["message"].as_str().unwrap().contains("evidence"),
        "{error}"
    );
    let why = desk
        .comment(agent, &task, "The page this was about is gone")
        .await;
    let card = desk
        .staged(
            agent,
            "issue.transition",
            moved(&task, "canceled", Some(why)),
        )
        .await;
    assert_eq!(card["recipient"], desk.owner.to_string());
    assert_eq!(desk.status(&task).await, "triage");
    // The person reads the reason and decides on the page.
    let path = format!("/approve/{}", card["id"].as_str().unwrap());
    let page = desk.lab.get(&path, &desk.cookie).await.is(200);
    for text in [
        "Cancel this issue?",
        "The page this was about is gone",
        "Button wording",
        "canceled",
    ] {
        assert!(page.body.contains(text), "{text}: {}", page.body);
    }
    assert!(
        desk.lab
            .get("/", &desk.cookie)
            .await
            .body
            .contains("Cancel this issue?")
    );
    let (csrf, rev) = (page.hidden("csrf"), page.hidden("rev"));
    let yes = [
        ("csrf", csrf.as_str()),
        ("rev", &rev),
        ("action", "approve"),
    ];
    desk.lab.submit(&path, &desk.cookie, &yes).await.is(303);
    assert_eq!(desk.status(&task).await, "canceled");

    // What an agent made and holds it may drop, with a reason. Its person hears of it.
    let own = desk.issue(agent, "Found a bug while working").await;
    let own = desk.assign(agent, &own, me).await;
    desk.refused(
        agent,
        400,
        "issue.transition",
        moved(&own, "canceled", None),
    )
    .await;
    let reason = json!({ "note": "Not a bug after all", "source_ref": format!("issue:{}", own["id"].as_str().unwrap()) });
    let gone = desk
        .ok(
            agent,
            "issue.transition",
            moved(&own, "canceled", Some(reason)),
        )
        .await;
    assert_eq!(gone["status"], "canceled");
    let page = desk.page(&own).await;
    assert!(
        page.contains("Not a bug after all") && page.contains("Reason"),
        "{page}"
    );
    let (event, ..) = desk.event(&own, "issue.transition").await;
    let told: Vec<Id> = sqlx::query_scalar(
        "SELECT t::uuid FROM sync_log l CROSS JOIN jsonb_array_elements(l.signals) s
         CROSS JOIN jsonb_array_elements_text(s->'to') t WHERE $1=ANY(l.event_ids)",
    )
    .bind(event)
    .fetch_all(&desk.lab.pool)
    .await
    .unwrap();
    assert_eq!(told, [desk.owner]);

    // Unassigned work, even of the agent itself, and work of a colleague are questions.
    let loose = desk.issue(agent, "Another find").await;
    let why = desk.comment(agent, &loose, "Found twice").await;
    let card = desk
        .staged(
            agent,
            "issue.transition",
            moved(&loose, "canceled", Some(why)),
        )
        .await;
    assert_eq!(card["recipient"], desk.owner.to_string());
    let (noor, _, theirs, _) = desk.colleague().await;
    let other = desk.issue(&theirs, "Invoice layout").await;
    let why = desk.comment(agent, &other, "Seems outdated").await;
    let card = desk
        .staged(
            agent,
            "issue.transition",
            moved(&other, "canceled", Some(why)),
        )
        .await;
    assert_eq!(card["recipient"], noor.to_string());
    desk.decide(&theirs, &card, "reject").await.is(200);
    assert_eq!(desk.status(&other).await, "triage");
}

#[tokio::test]
async fn an_issue_shows_whose_word_its_proof_is() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let finished = async |title: &str, by: &Device, text: &str| {
        let task = desk.issue(&desk.person, title).await;
        let task = desk.assign(&desk.person, &task, me).await;
        let proof = desk.comment(by, &task, text).await;
        desk.ok(agent, "issue.transition", moved(&task, "done", Some(proof)))
            .await;
        (
            desk.proof(&task).await["by"].clone(),
            desk.page(&task).await,
        )
    };
    let (by, page) = finished("Button wording", agent, "All tests pass").await;
    assert_eq!(by, "agent");
    assert!(
        page.contains("All tests pass") && page.contains("Only the agent itself"),
        "{page}"
    );
    let (by, page) = finished("Header wording", &desk.person, "Checked, looks good").await;
    assert_eq!(by, "person");
    assert!(
        page.contains("<dt>Whose word</dt><dd>A person</dd>"),
        "{page}"
    );
    // A person finishing it is their word, whatever the source.
    let task = desk.issue(&desk.person, "Footer wording").await;
    assert_eq!(desk.proof(&task).await, Value::Null);
    let said = desk.comment(agent, &task, "Done").await;
    desk.ok(
        &desk.person,
        "issue.transition",
        moved(&task, "done", Some(said)),
    )
    .await;
    assert_eq!(desk.proof(&task).await["by"], "person");
}

#[tokio::test]
async fn only_a_reported_merge_counts_as_an_outside_event() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let b = bound(&lab, &cookie).await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let proof = async || {
        let input = json!({ "ref": format!("issue:{}", b.issue) });
        b.person
            .op(&lab, "issue.get", input, &key())
            .await
            .is(200)
            .json()["data"]["proof"]
            .clone()
    };
    let assign =
        json!({ "id": b.issue, "expected": "1", "patch": { "assignee": agent.id("actor_id") } });
    b.person
        .op(&lab, "issue.update", assign, &key())
        .await
        .is(200);
    let link: Id = sqlx::query_scalar("SELECT id FROM comments WHERE issue_id=$1")
        .bind(b.issue)
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    let mine = json!({ "note": "Merged, I say", "source_ref": format!("comment:{link}") });
    b.set("status='in_progress'").await;
    let hand = json!({ "id": b.issue, "expected": "2", "status": "in_review", "evidence": mine });
    agent
        .op(&lab, "issue.transition", hand, &key())
        .await
        .is(200);
    // A linked pull request that is still open proves nothing, even if a person linked it.
    assert_eq!(proof().await["by"], "agent");
    b.deliver("w-1", 1, "merged", "aaa").await;
    let now = proof().await;
    assert_eq!(now["by"], "pull_request", "{now}");
}

#[tokio::test]
async fn projects_and_labels_of_others_are_only_suggested() {
    let desk = Desk::new().await;
    let agent = &desk.agent;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let (noor, cookie, theirs, _) = desk.colleague().await;
    let (area, label) = (Id::new_v4(), Id::new_v4());
    let mut input = project(area, "0", "Billing");
    input["goal"] = json!("Bill everybody once");
    desk.ok(&theirs, "project.save", input).await;
    let tag = |id: Id, rev: &str, name: &str| json!({ "id": id, "expected": rev, "name": name, "color": "#aa0000" });
    desk.ok(&theirs, "label.save", tag(label, "0", "money"))
        .await;

    let error = desk
        .refused(agent, 400, "project.save", project(area, "1", "Invoices"))
        .await;
    assert!(
        error["message"].as_str().unwrap().contains("person"),
        "{error}"
    );
    let mut input = project(area, "1", "Invoices");
    input["evidence"] = cites(&source);
    let card = desk.staged(agent, "project.save", input).await;
    assert_eq!(card["recipient"], noor.to_string());
    let path = format!("/approve/{}", card["id"].as_str().unwrap());
    desk.lab.get(&path, &desk.cookie).await.is(404);
    let page = desk.lab.get(&path, &cookie).await.is(200).body;
    // The goal the agent left out would be cleared, so the person sees that too.
    for text in [
        "Save the project “Invoices”?",
        "Billing",
        "Bill everybody once",
    ] {
        assert!(page.contains(text), "{text}: {page}");
    }
    let name = async || -> (String, i64) {
        sqlx::query_as("SELECT name,rev FROM projects WHERE id=$1")
            .bind(area)
            .fetch_one(&desk.lab.pool)
            .await
            .unwrap()
    };
    assert_eq!(name().await, ("Billing".into(), 1));
    desk.decide(&theirs, &card, "approve").await.is(200);
    assert_eq!(name().await, ("Invoices".into(), 2));

    let mut input = tag(label, "1", "cash");
    input["evidence"] = cites(&source);
    let card = desk.staged(agent, "label.save", input).await;
    assert_eq!(card["recipient"], noor.to_string());
    desk.decide(&theirs, &card, "approve").await.is(200);
    assert_eq!(
        desk.lab
            .count("SELECT count(*) FROM labels WHERE workspace_id=$1 AND name='cash'")
            .await,
        1
    );

    // New ones, and those of its own person, it saves itself.
    desk.ok(agent, "project.save", project(desk.project, "1", "Cart"))
        .await;
    let fresh = Id::new_v4();
    desk.ok(agent, "label.save", tag(fresh, "0", "bug")).await;
    desk.ok(agent, "label.save", tag(fresh, "1", "defect"))
        .await;
}

#[tokio::test]
async fn the_same_suggestion_is_made_once() {
    let desk = Desk::new().await;
    let agent = &desk.agent;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let other = desk.issue(&desk.person, "Fee table").await;
    let draft = |title: &str, on: &Value| json!({ "id": Id::new_v4(), "mode": "draft", "fields": { "title": title }, "evidence": cites(on) });
    let input = draft("Pay out weekly", &source);
    let once = key();
    let card = agent
        .op(&desk.lab, "issue.create", input.clone(), &once)
        .await
        .is(202)
        .json();
    let first = card["data"]["id"].as_str().unwrap().to_owned();
    // A repeated call is the same call.
    let again = agent
        .op(&desk.lab, "issue.create", input, &once)
        .await
        .is(202)
        .json();
    assert_eq!(again["data"]["id"], first.as_str());
    let error = desk
        .refused(
            agent,
            409,
            "issue.create",
            draft(" pay out WEEKLY ", &source),
        )
        .await;
    assert!(
        error["message"].as_str().unwrap().contains(&first),
        "{error}"
    );
    let call = json!({ "op": "issue.create", "input": draft("Pay out weekly", &source), "idempotency_key": key() });
    let (reply, failed) = agent.tool(&desk.lab, "/mcp", "zack_issue", call).await;
    assert!(failed && reply.to_string().contains(&first), "{reply}");
    let write = json!({ "op": "issue.create", "input": draft("Pay out weekly", &source) });
    let call = json!({ "writes": [write], "idempotency_key": key() });
    let (reply, failed) = agent.tool(&desk.lab, "/mcp/code", "apply", call).await;
    assert!(failed && reply.to_string().contains(&first), "{reply}");
    let open = "SELECT count(*) FROM proposals WHERE workspace_id=$1 AND state='pending'";
    assert_eq!(desk.lab.count(open).await, 1);

    // Another title, another source and another author are other suggestions.
    desk.staged(agent, "issue.create", draft("Pay out daily", &source))
        .await;
    desk.staged(agent, "issue.create", draft("Pay out weekly", &other))
        .await;
    let second = desk
        .lab
        .connect(&desk.cookie, "Claude Code", "zack-cli")
        .await;
    desk.staged(&second, "issue.create", draft("Pay out weekly", &source))
        .await;
    // One that nobody can accept any more, because the issue moved on, does not block a new one.
    let reword = |rev: &Value| json!({ "id": other["id"], "expected": rev, "patch": { "title": "Fees" }, "evidence": cites(&source) });
    desk.staged(agent, "issue.update", reword(&other["rev"]))
        .await;
    desk.refused(agent, 409, "issue.update", reword(&other["rev"]))
        .await;
    let moved_on = desk.assign(&desk.person, &other, desk.owner).await;
    desk.staged(agent, "issue.update", reword(&moved_on["rev"]))
        .await;
    // Once it is decided, it may come up again.
    desk.decide(&desk.person, &card["data"], "reject")
        .await
        .is(200);
    desk.staged(agent, "issue.create", draft("Pay out weekly", &source))
        .await;
}

#[tokio::test]
async fn the_same_suggestion_at_the_same_moment_is_made_once() {
    let desk = Desk::new().await;
    let agent = &desk.agent;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let open = "SELECT count(*) FROM proposals WHERE workspace_id=$1 AND state='pending'";
    for round in 1..=5 {
        let draft = || {
            json!({ "id": Id::new_v4(), "mode": "draft", "fields": { "title": format!("Round {round}") },
                "evidence": cites(&source) })
        };
        let (one, two, three) = tokio::join!(
            desk.op(agent, "issue.create", draft()),
            desk.op(agent, "issue.create", draft()),
            desk.op(agent, "issue.create", draft()),
        );
        let (made, refused): (Vec<_>, Vec<_>) =
            [one, two, three].into_iter().partition(|r| r.status == 202);
        assert_eq!((made.len(), refused.len()), (1, 2), "round {round}");
        let first = made[0].json()["data"]["id"].as_str().unwrap().to_owned();
        for reply in refused {
            let error = reply.is(409).json()["error"]["message"].to_string();
            assert!(error.contains(&first), "{error}");
        }
        assert_eq!(desk.lab.count(open).await, round);
    }
    // The same object id three times with a new key each: a client that forgot its first call.
    let id = Id::new_v4();
    let draft = || json!({ "id": id, "mode": "draft", "fields": { "title": "Fixed" }, "evidence": cites(&source) });
    let first = desk.staged(agent, "issue.create", draft()).await;
    let first = first["id"].as_str().unwrap();
    for _ in 0..2 {
        let error = desk.refused(agent, 409, "issue.create", draft()).await;
        assert!(
            error["message"].as_str().unwrap().contains(first),
            "{error}"
        );
    }
}

/// Who gave the work and who put it on the list decides later whether a machine may start it.
#[tokio::test]
async fn the_history_tells_a_person_from_an_agent() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let second = desk
        .lab
        .connect(&desk.cookie, "Claude Code", "zack-cli")
        .await;
    let set_by = async |issue: &Value, field: &str| -> (String, Id, Id) {
        sqlx::query_as(
            "SELECT a.kind,e.actor_id,e.connection_id FROM audit_events e
             JOIN actors a ON a.workspace_id=e.workspace_id AND a.id=e.actor_id
             CROSS JOIN jsonb_array_elements(e.safe_changes) c
             WHERE $1=ANY(e.subjects) AND c->>'field'=$2 ORDER BY e.sync_seq DESC LIMIT 1",
        )
        .bind(format!("issue:{}", issue["id"].as_str().unwrap()))
        .bind(field)
        .fetch_one(&desk.lab.pool)
        .await
        .unwrap()
    };
    let who =
        |kind: &str, by: &Device| (kind.to_owned(), by.id("actor_id"), by.id("connection_id"));
    for (by, kind) in [(&desk.person, "human"), (&second, "agent")] {
        let task = desk.issue(&desk.person, kind).await;
        // Between agents of one person nobody has to agree.
        let task = desk.assign(by, &task, me).await;
        desk.ok(by, "issue.transition", moved(&task, "todo", None))
            .await;
        assert_eq!(set_by(&task, "assignee").await, who(kind, by));
        assert_eq!(set_by(&task, "status").await, who(kind, by));
        // Assigned right when it was created.
        let fields = json!({ "title": "Born assigned", "project": desk.project, "assignee": me });
        let input = json!({ "id": Id::new_v4(), "mode": "commit", "fields": fields });
        let task = desk.ok(by, "issue.create", input).await["value"].clone();
        assert_eq!(set_by(&task, "assignee").await, who(kind, by));
    }
    assert_eq!(agent.id("actor_id"), me);
}

#[tokio::test]
async fn private_issues_stay_out_of_an_agents_reach() {
    let desk = Desk::new().await;
    let agent = &desk.agent;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let input = json!({ "id": Id::new_v4(), "mode": "commit", "fields": { "title": "Salary talk", "scope": "private" } });
    let hidden = desk.ok(&desk.person, "issue.create", input).await["value"].clone();
    for status in ["done", "canceled"] {
        let input = moved(&hidden, status, Some(cites(&source)));
        desk.refused(agent, 404, "issue.transition", input).await;
    }
    // It cannot be named as a proof either.
    let task = desk.issue(&desk.person, "Button wording").await;
    let task = desk.assign(&desk.person, &task, agent.id("actor_id")).await;
    let reply = desk
        .op(
            agent,
            "issue.transition",
            moved(&task, "done", Some(cites(&hidden))),
        )
        .await;
    assert!(!reply.status.is_success(), "{}", reply.body);
    // What it could not read back it does not write alone.
    let mut input = json!({ "id": Id::new_v4(), "mode": "commit", "fields": { "title": "Note to self", "scope": "private" } });
    input["evidence"] = cites(&source);
    desk.staged(agent, "issue.create", input).await;
}

#[tokio::test]
async fn only_the_owner_holds_the_switch() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let (_, other, ..) = desk.colleague().await;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let task = desk.issue(&desk.person, "Button wording").await;
    let task = desk.assign(&desk.person, &task, me).await;
    let policy = async || -> Value {
        sqlx::query_scalar("SELECT policy FROM actors WHERE id=$1")
            .bind(me)
            .fetch_one(&desk.lab.pool)
            .await
            .unwrap()
    };
    let home = desk.lab.get("/", &desk.cookie).await.is(200).body;
    assert!(home.contains("href=\"/agents\""));
    let page = desk.lab.get("/agents", &desk.cookie).await.is(200);
    check_page("agents", &page);
    assert!(page.body.contains("Codex") && page.body.contains("Creates and finishes issues"));
    // A colleague neither sees the agent nor changes it. Naming it says nothing.
    let page = desk.lab.get("/agents", &other).await.is(200);
    assert!(!page.body.contains(&me.to_string()));
    desk.switch(&other, desk.agent.id("actor_id"), "ask").await;
    assert_eq!(policy().await, json!({}));

    desk.switch(&desk.cookie, me, "ask").await.is(303);
    assert_eq!(policy().await, json!({ "commit": false }));
    let who: Id = sqlx::query_scalar(
        "SELECT actor_id FROM audit_events WHERE op='agent.restrict' AND $1=ANY(subjects)",
    )
    .bind(format!("actor:{me}"))
    .fetch_one(&desk.lab.pool)
    .await
    .unwrap();
    assert_eq!(who, desk.owner);
    assert!(
        desk.lab
            .get("/agents", &desk.cookie)
            .await
            .body
            .contains("You approve new issues · You finish")
    );
    desk.refused(
        agent,
        403,
        "issue.transition",
        moved(&task, "done", Some(cites(&source))),
    )
    .await;
    let mut input =
        json!({ "id": Id::new_v4(), "mode": "commit", "fields": { "title": "A find" } });
    input["evidence"] = cites(&source);
    desk.staged(agent, "issue.create", input).await;

    // No token opens the switch again: not the agent's, not the person's, not without the form.
    let csrf = desk.lab.get("/agents", &desk.cookie).await.hidden("csrf");
    let id = me.to_string();
    let fields = [("csrf", csrf.as_str()), ("agent", &id), ("action", "alone")];
    for device in [agent, &desk.person] {
        let request = Request::post("/agents")
            .header(header::CONTENT_TYPE, FORM)
            .header(header::AUTHORIZATION, device.bearer())
            .header(header::ORIGIN, "null")
            .header("sec-fetch-site", "same-origin");
        let reply = desk
            .lab
            .send(request.body(Body::from(form(&fields))).unwrap())
            .await;
        assert!(
            !reply.status.is_success() && !reply.status.is_redirection(),
            "{}",
            reply.status
        );
    }
    let bad = [("csrf", "x"), ("agent", id.as_str()), ("action", "alone")];
    desk.lab.submit("/agents", &desk.cookie, &bad).await.is(403);
    let request = Request::post("/agents")
        .header(header::CONTENT_TYPE, FORM)
        .header(header::COOKIE, &desk.cookie)
        .header(header::ORIGIN, "https://elsewhere.test")
        .header("sec-fetch-site", "cross-site");
    let reply = desk
        .lab
        .send(request.body(Body::from(form(&fields))).unwrap())
        .await;
    assert_eq!(reply.status, 403);
    assert_eq!(policy().await, json!({ "commit": false }));
    // No operation knows the policy either.
    let ops = desk
        .lab
        .count("SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op='agent.allow'")
        .await;
    assert_eq!(ops, 0);

    desk.switch(&desk.cookie, me, "alone").await.is(303);
    assert_eq!(policy().await, json!({}));
    desk.ok(
        agent,
        "issue.transition",
        moved(&task, "done", Some(cites(&source))),
    )
    .await;
}

#[tokio::test]
async fn an_agent_leaves_the_words_of_others_alone() {
    let desk = Desk::new().await;
    let agent = &desk.agent;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let reword = |issue: &Value, on: &Value| json!({ "id": issue["id"], "expected": issue["rev"], "patch": { "title": "Better words" }, "evidence": cites(on) });
    let own = desk.issue(agent, "Found a bug").await;
    let saved = desk.ok(agent, "issue.update", reword(&own, &source)).await;
    assert_eq!(saved["value"]["title"], "Better words");
    let task = desk.issue(&desk.person, "Button wording").await;
    desk.staged(agent, "issue.update", reword(&task, &source))
        .await;
    // Once a person wrote into it, it is no longer only the agent's.
    let mut edit = reword(&saved["value"], &source);
    edit["patch"] = json!({ "body": "Seen on staging" });
    let edited = desk.ok(&desk.person, "issue.update", edit).await["value"].clone();
    let mut again = reword(&edited, &source);
    again["patch"] = json!({ "title": "Other words" });
    desk.staged(agent, "issue.update", again).await;
}

#[tokio::test]
async fn a_proof_belongs_to_the_step_it_came_with() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let finish = |issue: &Value, proof: Option<Value>| moved(issue, "done", proof);

    // What an issue was created on proves its end only once somebody says so, in the same words too.
    let fields = json!({ "title": "Found a bug", "project": desk.project, "assignee": me });
    let mut input = json!({ "id": Id::new_v4(), "mode": "commit", "fields": fields });
    input["evidence"] = cites(&source);
    let own = desk.ok(agent, "issue.create", input).await["value"].clone();
    assert_eq!(desk.proof(&own).await, Value::Null);
    desk.ok(
        agent,
        "issue.transition",
        finish(&own, Some(cites(&source))),
    )
    .await;
    let proof = desk.proof(&own).await;
    assert_eq!(
        (&proof["by"], &proof["note"]),
        (&json!("agent"), &json!("Seen while working"))
    );
    let page = desk.page(&own).await;
    assert!(
        page.contains("<dt>Source</dt>") && page.contains("Payout schedule"),
        "{page}"
    );

    // A note on the way is no proof, whoever finishes the issue later.
    let task = desk.issue(&desk.person, "Button wording").await;
    let task = desk.assign(&desk.person, &task, me).await;
    let mut waiting = cites(&source);
    waiting["note"] = json!("Still waiting for the fix");
    let task = desk
        .ok(
            agent,
            "issue.transition",
            moved(&task, "todo", Some(waiting)),
        )
        .await;
    let task = desk
        .ok(&desk.person, "issue.transition", finish(&task, None))
        .await;
    assert_eq!(desk.proof(&task).await, Value::Null);
    assert!(!desk.page(&task).await.contains("Still waiting"));

    // Reopening takes a proof away, and taking that back returns it.
    let task = desk
        .ok(&desk.person, "issue.transition", moved(&task, "todo", None))
        .await;
    let said = desk.comment(&desk.person, &task, "Checked it").await;
    let task = desk
        .ok(&desk.person, "issue.transition", finish(&task, Some(said)))
        .await;
    let before = desk.proof(&task).await;
    assert_eq!(before["by"], "person");
    desk.ok(&desk.person, "issue.transition", moved(&task, "todo", None))
        .await;
    assert_eq!(desk.proof(&task).await, Value::Null);
    let (event, ..) = desk.event(&task, "issue.transition").await;
    desk.undo(&desk.person, event).await.is(200);
    assert_eq!(desk.status(&task).await, "done");
    assert_eq!(desk.proof(&task).await, before);
}

#[tokio::test]
async fn a_review_needs_the_proof_and_the_right_to_ask_for_it() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let sibling = desk
        .lab
        .connect(&desk.cookie, "Claude Code", "zack-cli")
        .await;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let task = desk.issue(&desk.person, "Refund flow").await;
    let task = desk.assign(&desk.person, &task, me).await;
    desk.lab
        .exec(
            "UPDATE issues SET review_required=true WHERE workspace_id=$1 AND title='Refund flow'",
        )
        .await;
    let done = moved(&task, "done", Some(cites(&source)));
    // Not its issue, and not allowed to finish: asking for the review is part of finishing.
    desk.refused(&sibling, 403, "issue.transition", done.clone())
        .await;
    desk.switch(&desk.cookie, me, "ask").await.is(303);
    desk.refused(agent, 403, "issue.transition", done.clone())
        .await;
    desk.switch(&desk.cookie, me, "alone").await.is(303);
    // Handing it in directly takes a proof as well.
    let error = desk
        .refused(
            agent,
            400,
            "issue.transition",
            moved(&task, "in_review", None),
        )
        .await;
    assert!(error.to_string().contains("evidence"), "{error}");
    assert_eq!(desk.status(&task).await, "triage");

    let handed = desk.ok(agent, "issue.transition", done).await;
    let before = desk.proof(&task).await;
    assert_eq!(
        (&handed["status"], &before["by"]),
        (&json!("in_review"), &json!("agent"))
    );
    // Accepting makes it the person's word, taking that back makes it the agent's again.
    desk.ok(
        &desk.person,
        "issue.transition",
        moved(&handed, "done", None),
    )
    .await;
    assert_eq!(desk.proof(&task).await["by"], "person");
    let (event, ..) = desk.event(&task, "issue.transition").await;
    desk.undo(&desk.person, event).await.is(200);
    assert_eq!(desk.status(&task).await, "in_review");
    assert_eq!(desk.proof(&task).await, before);
}

#[tokio::test]
async fn an_outdated_suggestion_offers_no_approval() {
    let desk = Desk::new().await;
    let agent = &desk.agent;
    let task = desk.issue(&desk.person, "Button wording").await;
    let why = desk.comment(agent, &task, "The page is gone").await;
    let cancel = moved(&task, "canceled", Some(why));
    let card = desk.staged(agent, "issue.transition", cancel).await;
    let path = format!("/approve/{}", card["id"].as_str().unwrap());
    let fresh = desk.lab.get(&path, &desk.cookie).await.is(200);
    assert!(fresh.body.contains(">Approve<"));
    let patch =
        json!({ "id": task["id"], "expected": task["rev"], "patch": { "priority": "high" } });
    desk.ok(&desk.person, "issue.update", patch).await;

    // The page that was still open, a new one, and the operation all say the same.
    let (csrf, rev) = (fresh.hidden("csrf"), fresh.hidden("rev"));
    let press = |action| [("csrf", csrf.as_str()), ("rev", &rev), ("action", action)];
    let old = desk
        .lab
        .submit(&path, &desk.cookie, &press("approve"))
        .await
        .is(409);
    let now = desk.lab.get(&path, &desk.cookie).await.is(200);
    for page in [old, now] {
        assert!(!page.body.contains(">Approve<"), "{}", page.body);
        assert!(
            page.body.contains(">Reject<") && page.body.contains("ask for a fresh suggestion"),
            "{}",
            page.body
        );
    }
    let error = desk.decide(&desk.person, &card, "approve").await.is(409);
    let error = error.json()["error"].clone();
    assert!(
        error["next_step"].as_str().unwrap().contains("fresh one"),
        "{error}"
    );
    assert_eq!(error["current_rev"], Value::Null);
    desk.lab
        .submit(&path, &desk.cookie, &press("reject"))
        .await
        .is(303);
    assert_eq!(desk.status(&task).await, "triage");
}

#[tokio::test]
async fn a_refusal_names_the_field_first_and_the_proof_second() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let task = desk.issue(&desk.person, "Button wording").await;
    desk.switch(&desk.cookie, me, "ask").await.is(303);
    let create =
        |title: &str| json!({ "id": Id::new_v4(), "mode": "commit", "fields": { "title": title } });
    let reword = |title: &str| json!({ "id": task["id"], "expected": task["rev"], "patch": { "title": title } });
    let dates = |proof: Option<Value>| {
        let mut input = project(desk.project, "1", "Checkout");
        input["start_date"] = json!("2027-02-01");
        input["target_date"] = json!("2027-01-01");
        if let Some(proof) = proof {
            input["evidence"] = proof;
        }
        input
    };
    let without_words = |mut input: Value| {
        input["evidence"] = cites(&source);
        input["evidence"]["note"] = json!(" ");
        input
    };
    let cases = [
        ("issue.create", create("A find"), "evidence"),
        ("issue.update", reword("Better words"), "evidence"),
        ("issue.create", create("  "), "title"),
        ("issue.update", reword("  "), "title"),
        ("project.save", dates(Some(cites(&source))), "target_date"),
        ("project.save", dates(None), "target_date"),
        ("issue.create", without_words(create("A find")), "evidence"),
        (
            "project.save",
            without_words(project(desk.project, "1", "Cart")),
            "evidence",
        ),
    ];
    for (op, input, field) in cases {
        let error = desk.refused(agent, 400, op, input.clone()).await;
        let tool = match op {
            "project.save" => "zack_project",
            _ => "zack_issue",
        };
        let call = json!({ "op": op, "input": input, "idempotency_key": key() });
        let (grouped, failed) = agent.tool(&desk.lab, "/mcp", tool, call).await;
        assert!(failed);
        let write = json!({ "op": op, "input": input });
        let call = json!({ "writes": [write], "idempotency_key": key() });
        let (batch, failed) = agent.tool(&desk.lab, "/mcp/code", "apply", call).await;
        assert!(failed);
        for said in [&error, &grouped, &batch] {
            let said = said.to_string();
            assert!(said.contains(field), "{op}: {said}");
            // Who sent a wrong field is not told that a proof is missing.
            assert!(
                field == "evidence" || !said.contains("valid evidence"),
                "{op}: {said}"
            );
        }
    }
}

#[tokio::test]
async fn a_closed_issue_opens_again_on_the_web() {
    let desk = Desk::new().await;
    let task = desk.issue(&desk.person, "Button wording").await;
    let path = format!("/issues/{}", task["id"].as_str().unwrap());
    let see = async || desk.lab.get(&path, &desk.cookie).await.is(200);
    assert!(!see().await.body.contains(">Reopen<"));
    let mut now = task.clone();
    for status in ["done", "canceled"] {
        now = desk
            .ok(&desk.person, "issue.transition", moved(&now, status, None))
            .await;
        let page = see().await;
        assert!(page.body.contains(">Reopen<"), "{}", page.body);
        let (csrf, rev) = (page.hidden("csrf"), page.hidden("rev"));
        let press = |csrf, rev| [("csrf", csrf), ("rev", rev), ("action", "reopen")];
        desk.lab
            .submit(&path, &desk.cookie, &press("x", rev.as_str()))
            .await
            .is(403);
        // Somebody edited it since. The person sees that version first.
        let patch =
            json!({ "id": now["id"], "expected": now["rev"], "patch": { "priority": "high" } });
        let patch = desk.ok(&desk.person, "issue.update", patch).await;
        let stale = desk
            .lab
            .submit(&path, &desk.cookie, &press(csrf.as_str(), rev.as_str()))
            .await
            .is(409);
        assert!(
            stale.body.contains("nothing was reopened"),
            "{}",
            stale.body
        );
        assert_eq!(desk.status(&task).await, status);
        let (csrf, rev) = (stale.hidden("csrf"), stale.hidden("rev"));
        assert_eq!(patch["value"]["rev"], rev.as_str());
        // A double tap reopens it once.
        for _ in 0..2 {
            desk.lab
                .submit(&path, &desk.cookie, &press(csrf.as_str(), rev.as_str()))
                .await
                .is(303);
        }
        assert_eq!(desk.status(&task).await, "todo");
        let input = json!({ "ref": format!("issue:{}", task["id"].as_str().unwrap()) });
        now = desk.ok(&desk.person, "issue.get", input).await;
    }
}

#[tokio::test]
async fn the_page_says_what_each_agent_may_really_do() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let cases = [
        (json!({}), "Creates and finishes issues", 200, 200),
        (
            json!({ "complete": false }),
            "Creates issues · You finish",
            200,
            403,
        ),
        (
            json!({ "commit": false, "complete": true }),
            "You approve new issues · It finishes",
            202,
            200,
        ),
        (
            json!({ "commit": false }),
            "You approve new issues · You finish",
            202,
            403,
        ),
    ];
    for (policy, words, creates, finishes) in cases {
        let task = desk.issue(&desk.person, "Button wording").await;
        let task = desk.assign(&desk.person, &task, me).await;
        sqlx::query("UPDATE actors SET policy=$2 WHERE id=$1")
            .bind(me)
            .bind(&policy)
            .execute(&desk.lab.pool)
            .await
            .unwrap();
        let page = desk.lab.get("/agents", &desk.cookie).await.is(200).body;
        let button = if finishes == 200 && creates == 200 {
            "Require my approval"
        } else {
            "Allow creating and finishing"
        };
        assert!(page.contains(words) && page.contains(button), "{page}");
        let fields = json!({ "title": format!("Find under {policy}") });
        let mut input = json!({ "id": Id::new_v4(), "mode": "commit", "fields": fields });
        input["evidence"] = cites(&source);
        desk.op(agent, "issue.create", input).await.is(creates);
        let done = moved(&task, "done", Some(cites(&source)));
        desk.op(agent, "issue.transition", done).await.is(finishes);
    }
}

#[tokio::test]
async fn only_the_word_of_a_person_on_this_work_is_theirs() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let task = desk.issue(&desk.person, "Button wording").await;
    let task = desk.assign(&desk.person, &task, me).await;
    let page = Id::new_v4();
    let input = json!({ "id": page, "expected": "0", "slug": "wording", "title": "Wording",
        "markdown": "Words.", "purpose": "knowledge", "scope": "workspace" });
    desk.ok(&desk.person, "page.save", input).await;
    let fact = async |on: &str| {
        let id = Id::new_v4();
        let input = json!({ "id": id, "page": page, "kind": "fact", "text": "It is done",
            "source_ref": on, "valid_from": Utc::now() });
        desk.ok(&desk.person, "fact.record", input).await;
        json!({ "note": "It is done", "source_ref": format!("fact:{id}") })
    };
    // The issue does not prove itself, also not through what somebody wrote down from it.
    let itself = fact(&format!("issue:{}", task["id"].as_str().unwrap())).await;
    let error = desk
        .refused(
            agent,
            400,
            "issue.transition",
            moved(&task, "done", Some(itself)),
        )
        .await;
    assert!(error.to_string().contains("evidence"), "{error}");

    // What a person wrote about other work is no word on this one.
    let other = desk.issue(&desk.person, "Fee table").await;
    let elsewhere = desk.comment(&desk.person, &other, "Looks good").await;
    let done = moved(&task, "done", Some(elsewhere));
    let done = desk.ok(agent, "issue.transition", done).await;
    assert_eq!(desk.proof(&task).await["by"], "agent");
    let task = desk
        .ok(&desk.person, "issue.transition", moved(&done, "todo", None))
        .await;

    // Their answer to a question on this issue is.
    let id = Id::new_v4();
    let ask = json!({ "id": id, "to": desk.owner, "issue": task["id"], "question": "Is it good?",
        "deadline": Utc::now() + TimeDelta::hours(1) });
    let asked = desk.ok(agent, "request.ask", ask).await;
    let reply = json!({ "id": id, "expected": asked["rev"], "reply": { "type": "answer", "text": "Yes, ship it" } });
    desk.ok(&desk.person, "request.answer", reply).await;
    let answer = json!({ "note": "Approved", "source_ref": format!("request:{id}") });
    desk.ok(
        agent,
        "issue.transition",
        moved(&task, "done", Some(answer)),
    )
    .await;
    assert_eq!(desk.proof(&task).await["by"], "person");
}

#[tokio::test]
async fn everybody_with_a_stake_hears_of_the_end() {
    let desk = Desk::new().await;
    let me = desk.agent.id("actor_id");
    let (noor, _, _, theirs) = desk.colleague().await;
    // Made by the agent of one person, held by the agent of another, ended by that other person.
    let task = desk.issue(&theirs, "Invoice layout").await;
    let task = desk.assign(&desk.person, &task, me).await;
    desk.ok(
        &desk.person,
        "issue.transition",
        moved(&task, "canceled", None),
    )
    .await;
    let (event, ..) = desk.event(&task, "issue.transition").await;
    let told: HashSet<Id> = sqlx::query_scalar(
        "SELECT t::uuid FROM sync_log l CROSS JOIN jsonb_array_elements(l.signals) s
         CROSS JOIN jsonb_array_elements_text(s->'to') t WHERE $1=ANY(l.event_ids)",
    )
    .bind(event)
    .fetch_all(&desk.lab.pool)
    .await
    .unwrap()
    .into_iter()
    .collect();
    assert_eq!(told, HashSet::from([theirs.id("actor_id"), noor, me]));
}

#[tokio::test]
async fn the_lead_decides_about_a_project_somebody_else_made() {
    let desk = Desk::new().await;
    let agent = &desk.agent;
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let (noor, _, theirs, _) = desk.colleague().await;
    let mut input = project(desk.project, "1", "Checkout");
    input["lead_id"] = json!(noor);
    desk.ok(&desk.person, "project.save", input.clone()).await;
    input["expected"] = json!("2");
    input["name"] = json!("Cart");
    input["evidence"] = cites(&source);
    let card = desk.staged(agent, "project.save", input).await;
    assert_eq!(card["recipient"], noor.to_string());
    // The person of the agent sees what it suggested, but the lead decides.
    let list = async |who: &Device| {
        let all = desk.ok(who, "proposal.list", json!({})).await;
        all.to_string().contains(card["id"].as_str().unwrap())
    };
    assert!(list(&desk.person).await);
    desk.decide(&desk.person, &card, "approve").await.is(403);
    // Somebody else does not even learn that there is one.
    let (_, email) = desk.lab.human("kim", "member").await;
    let cookie = desk.lab.sign_in(&email).await;
    let kim = desk.lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    assert!(!list(&kim).await);
    let hidden = desk.decide(&kim, &card, "approve").await.is(404).json();
    let unknown = json!({ "id": Id::new_v4(), "rev": "1" });
    let nothing = desk.decide(&kim, &unknown, "approve").await.is(404).json();
    assert_eq!(hidden["error"], nothing["error"]);
    desk.decide(&theirs, &card, "approve").await.is(200);
}

#[tokio::test]
async fn an_agent_drops_what_another_agent_of_its_person_made() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let sibling = desk
        .lab
        .connect(&desk.cookie, "Claude Code", "zack-cli")
        .await;
    let found = desk.issue(&sibling, "Found a bug").await;
    let why = desk.comment(agent, &found, "Found twice").await;
    // Holding it is what counts, not having made it.
    let card = desk
        .staged(
            &sibling,
            "issue.transition",
            moved(&found, "canceled", Some(why.clone())),
        )
        .await;
    assert_eq!(card["recipient"], desk.owner.to_string());
    let held = desk.assign(&sibling, &found, me).await;
    let gone = moved(&held, "canceled", Some(why));
    desk.ok(agent, "issue.transition", gone).await;
    assert_eq!(desk.status(&found).await, "canceled");
}

#[tokio::test]
async fn an_undo_spares_what_came_later() {
    let desk = Desk::new().await;
    let (agent, me) = (&desk.agent, desk.agent.id("actor_id"));
    let source = desk.issue(&desk.person, "Payout schedule").await;
    let task = desk.issue(&desk.person, "Button wording").await;
    let task = desk.assign(&desk.person, &task, me).await;
    let done = moved(&task, "done", Some(cites(&source)));
    let done = desk.ok(agent, "issue.transition", done).await;
    let (event, ..) = desk.event(&task, "issue.transition").await;
    let patch = json!({ "title": "Better words" });
    let patch = json!({ "id": done["id"], "expected": done["rev"], "patch": patch });
    desk.ok(&desk.person, "issue.update", patch).await;
    desk.undo(&desk.person, event).await.is(200);
    let input = json!({ "ref": format!("issue:{}", task["id"].as_str().unwrap()) });
    let now = desk.ok(&desk.person, "issue.get", input).await;
    assert_eq!(
        (&now["status"], &now["title"]),
        (&json!("triage"), &json!("Better words"))
    );
    // Once the same thing changed again, there is nothing left to take back.
    let done = moved(&now, "done", Some(cites(&source)));
    let done = desk.ok(agent, "issue.transition", done).await;
    let (event, ..) = desk.event(&task, "issue.transition").await;
    desk.ok(&desk.person, "issue.transition", moved(&done, "todo", None))
        .await;
    desk.undo(&desk.person, event).await.is(409);
    assert_eq!(desk.status(&task).await, "todo");
}
