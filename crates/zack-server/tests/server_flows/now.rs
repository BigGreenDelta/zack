//! What an agent does right now: its computer says it every few seconds, and its person reads it.
use super::*;
use std::sync::Mutex;
use tracing_subscriber::{Layer, layer::SubscriberExt};

const NOW: &str = "/api/v1/now";

struct Desk {
    lab: Lab,
    app: Device,
    agent: Device,
    session: Id,
}
impl Desk {
    async fn new() -> Self {
        let lab = Lab::new().await;
        let (_, cookie) = lab.owner().await;
        let app = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
        let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
        let session = Id::new_v4();
        Self {
            lab,
            app,
            agent,
            session,
        }
    }
    /// As every listener does, also one from before this.
    async fn beat(&self, extra: Value) -> Value {
        let mut input = json!({"session_id":self.session,"state":"working","listener":true});
        for (name, value) in extra.as_object().unwrap() {
            input[name] = value.clone();
        }
        let key = format!("beat-{}", Id::new_v4());
        let reply = self.agent.op(&self.lab, "session.beat", input, &key).await;
        reply.is(200).json()["data"].clone()
    }
    /// An issue that this agent takes on.
    async fn begun(&self, title: &str, who: &Device) -> Value {
        let fields = json!({"title":title,"assignee":who.id("actor_id")});
        let new = json!({"id":Id::new_v4(),"mode":"commit","fields":fields});
        let new = self.saves(&self.app, "issue.create", new).await["value"].clone();
        self.moves(who, &new, "in_progress").await
    }
    async fn moves(&self, who: &Device, issue: &Value, to: &str) -> Value {
        let input = json!({"id":issue["id"],"expected":issue["rev"],"status":to});
        self.saves(who, "issue.transition", input).await
    }
    async fn saves(&self, who: &Device, op: &str, input: Value) -> Value {
        let key = format!("now-{}", Id::new_v4());
        who.op(&self.lab, op, input, &key).await.is(200).json()["data"].clone()
    }
    async fn tell(&self, who: &Device, body: &Value) -> Res {
        let (bearer, token) = (who.bearer(), who.text("access_token"));
        let extra = [("authorization", bearer.as_str())];
        let (kind, body) = ("application/json", body.to_string());
        let lab = &self.lab;
        lab.proven(&who.key, "POST", NOW, kind, body, token, &extra)
            .await
    }
    fn does(&self, verb: &str, object: &str, ago: u32) -> Value {
        let doing = json!({"verb":verb,"object":object});
        json!({"sessions":[{"session":self.session,"doing":doing,"ago":ago}]})
    }
    async fn seen_by(&self, who: &Device) -> Vec<Value> {
        let now = who.read(&self.lab, NOW).await.is(200).json();
        now["sessions"].as_array().unwrap().clone()
    }
    /// What it hears of the agents of others.
    async fn others(&self, who: &Device) -> Value {
        who.read(&self.lab, NOW).await.is(200).json()["others"].clone()
    }
    async fn ends(&self, who: &Device, connection: &str) -> Res {
        const END: &str = "/api/v1/connections/end";
        let (bearer, token) = (who.bearer(), who.text("access_token"));
        let extra = [("authorization", bearer.as_str())];
        let (kind, body) = ("application/json", json!({"id":connection}).to_string());
        let lab = &self.lab;
        lab.proven(&who.key, "POST", END, kind, body, token, &extra)
            .await
    }
}

/// Whoever may not see what an agent does hears that it is at work, and no longer than its person.
#[tokio::test]
async fn everybody_counts_the_agents_at_work_by_one_clock() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let (_, email) = lab.human("noor", "member").await;
    let cookie = lab.sign_in(&email).await;
    let noor = lab.connect(&cookie, "Another Mac", "zack-app").await;
    assert_eq!(desk.others(&noor).await, json!([]));
    desk.beat(json!({})).await;
    let mine = desk.seen_by(&desk.app).await;
    assert_eq!(
        desk.others(&desk.app).await,
        json!([]),
        "its own are no others"
    );
    assert_eq!(desk.others(&desk.agent).await, Value::Null);
    let one = json!([{"session":mine[0]["session"],"state":"working"}]);
    assert_eq!(desk.others(&noor).await, one);
    let page = lab.get("/now", &cookie).await.is(200);
    assert!(page.body.contains("1 agent of others works"));
    assert!(!page.body.contains("No agent is at work"));
    // Its computer is gone, and says no goodbye.
    lab.exec(
        "UPDATE agent_sessions SET last_seen=now()-interval '100 seconds' WHERE workspace_id=$1",
    )
    .await;
    assert_eq!(desk.seen_by(&desk.app).await, Vec::<Value>::new());
    assert_eq!(desk.others(&noor).await, json!([]));
    let page = lab.get("/now", &cookie).await.is(200);
    assert!(page.body.contains("No agent is at work"));
}

/// The person of an agent ends it, and so does whoever runs the workspace. Nobody else does.
#[tokio::test]
async fn an_agent_is_disconnected_by_its_person_or_an_admin() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let (_, email) = lab.human("noor", "member").await;
    let cookie = lab.sign_in(&email).await;
    let noor = lab.connect(&cookie, "Another Mac", "zack-app").await;
    let hers = lab.connect(&cookie, "Hermes", "zack-cli").await;
    desk.beat(json!({})).await;

    let codex = desk.agent.text("connection_id");
    desk.ends(&noor, codex).await.is(404);
    desk.ends(&desk.agent, codex).await.is(403);
    assert_eq!(desk.seen_by(&desk.app).await.len(), 1, "nothing happened");
    // An admin ends agents, and not the computers of other people.
    desk.ends(&desk.app, noor.text("connection_id"))
        .await
        .is(404);
    noor.read(lab, NOW).await.is(200);

    desk.ends(&desk.app, codex).await.is(200);
    desk.agent.read(lab, NOW).await.is(401);
    assert_eq!(desk.seen_by(&desk.app).await, Vec::<Value>::new());
    desk.ends(&desk.app, codex).await.is(404);
    desk.ends(&desk.app, hers.text("connection_id"))
        .await
        .is(200);
    hers.read(lab, NOW).await.is(401);

    let again = lab.connect(&cookie, "Hermes", "zack-cli").await;
    desk.ends(&noor, again.text("connection_id")).await.is(200);
    again.read(lab, NOW).await.is(401);
}

/// The text of every statement of this thread. A test and the server it calls share one.
#[derive(Clone, Default)]
struct Statements(Arc<Mutex<Vec<String>>>);
impl<S: tracing::Subscriber> Layer<S> for Statements {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() == "sqlx::query" {
            let mut text = String::new();
            event.record(
                &mut |field: &tracing::field::Field, value: &dyn std::fmt::Debug| {
                    if matches!(field.name(), "summary" | "db.statement") {
                        text += &format!("{value:?} ");
                    }
                },
            );
            self.0.lock().unwrap().push(text);
        }
    }
}

/// Every few seconds from every session: nobody waits for it, and nothing of it is kept.
#[tokio::test]
async fn a_hundred_signs_leave_nothing_and_wait_for_nobody() {
    let desk = Desk::new().await;
    desk.beat(json!({})).await;
    let rows = async || {
        let mut rows = vec![];
        for sql in [
            "SELECT count(*) FROM operation_receipts WHERE workspace_id=$1",
            "SELECT count(*) FROM sync_log WHERE workspace_id=$1",
            "SELECT count(*) FROM audit_events WHERE workspace_id=$1",
            "SELECT count(*) FROM agent_sessions WHERE workspace_id=$1",
            "SELECT sum(rev)::bigint FROM agent_sessions WHERE workspace_id=$1",
            "SELECT sync_seq FROM workspaces WHERE id=$1",
        ] {
            rows.push(desk.lab.count(sql).await);
        }
        rows
    };
    let before = rows().await;
    // Another writer holds the workspace the whole time.
    let mut writer = desk.lab.pool.begin().await.unwrap();
    sqlx::query(zack_core::HOLD)
        .bind(desk.lab.ws)
        .execute(&mut *writer)
        .await
        .unwrap();
    let said = Statements::default();
    // With only one of these, `tracing` asks the thread that logs first whether anybody listens, and
    // that can be the one of another test.
    let _other = tracing::Dispatch::new(tracing_subscriber::registry());
    let guard = tracing::subscriber::set_default(tracing_subscriber::registry().with(said.clone()));
    let signs = async {
        for n in 0..100 {
            let sign = desk.does("edit", &format!("src/{n}.rs"), 0);
            let heard = desk.tell(&desk.agent, &sign).await.is(200).json();
            assert_eq!(heard, json!({"known":[desk.session]}));
        }
    };
    tokio::time::timeout(Duration::from_secs(30), signs)
        .await
        .expect("no sign waits for the writer");
    drop(guard);
    writer.rollback().await.unwrap();
    assert_eq!(rows().await, before);
    let said = said.0.lock().unwrap().clone();
    assert!(!said.is_empty() && said.len() <= 100 * 10, "{}", said.len());
    let writes: Vec<&String> = said
        .iter()
        .filter(|text| {
            ["INSERT", "UPDATE", "DELETE"]
                .iter()
                .any(|w| text.contains(w))
        })
        .collect();
    assert_eq!(writes.len(), 200, "{:?}", &writes[..writes.len().min(6)]);
    let sessions = desk.seen_by(&desk.app).await;
    assert_eq!(sessions[0]["doing"]["object"], "src/99.rs");
}

#[tokio::test]
async fn only_the_person_of_an_agent_reads_what_it_does() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let (_, email) = lab.human("noor", "admin").await;
    let cookie = lab.sign_in(&email).await;
    let other = lab.connect(&cookie, "Another Mac", "zack-app").await;
    let stranger = lab.connect(&cookie, "Another agent", "zack-cli").await;
    let issue = desk.begun("Round up", &desk.agent).await["id"].clone();
    desk.beat(json!({"issue":issue})).await;
    desk.tell(&desk.agent, &desk.does("run", "cargo test", 8))
        .await
        .is(200);

    let seen = desk.seen_by(&desk.app).await;
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0]["doing"],
        json!({"verb":"run","object":"cargo test"})
    );
    assert_eq!(
        (&seen[0]["issue"], &seen[0]["state"]),
        (&issue, &json!("working"))
    );
    assert_eq!(seen[0]["actor"], json!(desk.agent.id("actor_id")));
    let sign: chrono::DateTime<Utc> = serde_json::from_value(seen[0]["sign"].clone()).unwrap();
    assert!(
        (8..60).contains(&(Utc::now() - sign).num_seconds()),
        "{sign}"
    );
    assert_eq!(
        desk.seen_by(&desk.agent).await,
        seen,
        "the agent sees itself"
    );
    for who in [&other, &stranger] {
        assert_eq!(desk.seen_by(who).await, Vec::<Value>::new());
        // Everybody has the session in their replica, and the line is not in it.
        let page = who
            .read(lab, "/api/v1/sync?since=0&limit=500")
            .await
            .is(200);
        assert!(
            page.body.contains(&desk.session.to_string()) || page.body.contains("agent_session")
        );
        assert!(!page.body.contains("cargo test") && !page.body.contains("doing"));
        // Nor can they say what it does.
        let heard = desk.tell(who, &desk.does("read", "x", 0)).await;
        match std::ptr::eq(who, &other) {
            true => drop(heard.is(403)),
            false => assert_eq!(heard.is(200).json()["known"], json!([])),
        }
    }
    let page = desk.app.read(lab, "/api/v1/sync?since=0&limit=500").await;
    assert!(!page.is(200).body.contains("cargo test"));
    assert_eq!(desk.seen_by(&desk.app).await, seen);

    // What is done is nobody's work any more, whatever the computer still says.
    lab.exec("UPDATE issues SET status='done' WHERE workspace_id=$1")
        .await;
    assert_eq!(desk.seen_by(&desk.app).await[0]["issue"], Value::Null);
}

/// A computer hears nothing when somebody else moves the issue, and goes on naming it.
#[tokio::test]
async fn an_issue_belongs_to_the_session_that_is_at_work_on_it() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let cookie = lab.sign_in("mara@example.test").await;
    let second = lab.connect(&cookie, "Second agent", "zack-cli").await;
    let taken = desk.begun("Round up", &desk.agent).await;
    let issue = &taken["id"];
    let on = async || {
        desk.beat(json!({"issue":issue})).await;
        desk.tell(&desk.agent, &desk.does("read", "x", 0))
            .await
            .is(200);
        let all = desk.seen_by(&desk.app).await;
        let has = all.iter().filter(|s| s["issue"] == *issue);
        has.map(|s| s["actor"].clone()).collect::<Vec<_>>()
    };
    let bound = async || {
        let sql =
            "SELECT count(*) FROM agent_sessions WHERE workspace_id=$1 AND issue_id IS NOT NULL";
        lab.count(sql).await
    };
    let id = |who: &Device| json!(who.id("actor_id"));
    assert_eq!(on().await, [id(&desk.agent)]);
    assert_eq!(bound().await, 1);
    // A person takes it back. The row of the session loses it at once, for everybody.
    let back = desk.moves(&desk.app, &taken, "in_review").await;
    assert_eq!(bound().await, 0);
    assert_eq!(on().await, Vec::<Value>::new());
    let to = json!({"id":issue,"expected":back["rev"],"patch":{"assignee":id(&second)}});
    let given = desk.saves(&desk.app, "issue.update", to).await["value"].clone();
    desk.moves(&second, &given, "in_progress").await;
    assert_eq!(on().await, Vec::<Value>::new(), "the other one has it");
    let session =
        json!({"session_id":Id::new_v4(),"state":"working","listener":true,"issue":issue});
    desk.saves(&second, "session.beat", session).await;
    assert_eq!(on().await, [id(&second)]);
    assert_eq!(bound().await, 1);
}

#[tokio::test]
async fn only_short_words_of_the_list_are_taken() {
    let desk = Desk::new().await;
    desk.beat(json!({})).await;
    let long = "a".repeat(61);
    for bad in [
        desk.does("steal", "x", 0),
        desk.does("read", "", 0),
        desk.does("read", &long, 0),
        desk.does("read", "a\nb", 0),
        json!({"sessions":[{"session":desk.session,"doing":null,"ago":0,"prompt":"x"}]}),
        json!({}),
    ] {
        desk.tell(&desk.agent, &bad).await.is(400);
    }
    let many = json!({"session":desk.session,"doing":null,"ago":null});
    let many = json!({"sessions":vec![many; 101]});
    desk.tell(&desk.agent, &many).await.is(400);
    // A copied token does not carry the signature.
    let bare = Request::post(NOW)
        .header(header::AUTHORIZATION, desk.agent.bearer())
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(desk.does("read", "x", 0).to_string()));
    let bare = desk.lab.send(bare.unwrap()).await;
    assert!(matches!(bare.status.as_u16(), 401 | 403), "{}", bare.status);
    assert_eq!(desk.seen_by(&desk.app).await[0]["doing"], Value::Null);
}

/// A listener from before this sends beats and nothing else. A line it never had is no news either.
#[tokio::test]
async fn an_older_listener_is_there_without_a_line() {
    let desk = Desk::new().await;
    desk.beat(json!({})).await;
    let seen = desk.seen_by(&desk.app).await;
    assert_eq!(seen[0]["state"], "working");
    for name in ["doing", "sign", "issue"] {
        assert_eq!(seen[0][name], Value::Null, "{name}");
    }
    desk.tell(&desk.agent, &desk.does("read", "x", 0))
        .await
        .is(200);
    desk.beat(json!({"state":"waiting_for_human"})).await;
    let seen = desk.seen_by(&desk.app).await;
    assert_eq!(seen[0]["state"], "waiting_for_human");
    // One that ended, or that nobody has heard of for long, is not at work.
    desk.lab
        .exec("UPDATE agent_sessions SET last_seen=now()-interval '1 hour' WHERE workspace_id=$1")
        .await;
    assert!(desk.seen_by(&desk.app).await.is_empty());
    let heard = desk.tell(&desk.agent, &desk.does("read", "x", 0)).await;
    assert_eq!(
        heard.is(200).json()["known"],
        json!([]),
        "it has to say everything"
    );
    assert!(desk.seen_by(&desk.app).await.is_empty());
    desk.beat(json!({})).await;
    assert_eq!(desk.seen_by(&desk.app).await.len(), 1);
    desk.beat(json!({"state":"idle","listener":false})).await;
    assert!(desk.seen_by(&desk.app).await.is_empty());
    // A computer that only waits for work is there, but no session.
    let waits = desk.agent.text("connection_id");
    desk.beat(json!({"session_id":waits,"state":"idle"})).await;
    assert!(desk.seen_by(&desk.app).await.is_empty());
}

/// The phone and a screen on the wall show the same, the ones that need somebody first.
#[tokio::test]
async fn the_page_shows_every_session_large_and_to_its_person_alone() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let page = async |cookie: &str| {
        let page = lab.get("/now", cookie).await.is(200);
        check_page("now", &page);
        page.body
    };
    let cookie = lab.sign_in("mara@example.test").await;
    let empty = page(&cookie).await;
    assert!(empty.contains("No agent is at work") && empty.contains("http-equiv=\"refresh\""));
    // Whoever is not signed in is asked to, and nothing loads itself again under their hands.
    let door = page("").await;
    assert!(door.contains("Sign in to Zack") && !door.contains("http-equiv=\"refresh\""));

    let issue = desk.begun("<b>Round up</b>", &desk.agent).await["id"].clone();
    desk.beat(json!({"issue":issue})).await;
    desk.tell(&desk.agent, &desk.does("edit", "src/<i>.rs", 8))
        .await
        .is(200);
    let full = page(&cookie).await;
    assert!(
        ["5 s", "10 s"].iter().any(|age| {
            full.contains(&format!("<em>Editing &lt;i&gt;.rs</em><i> · {age}</i>"))
        })
    );
    assert!(full.contains("&lt;b&gt;Round up&lt;/b&gt;"));
    assert!(full.contains(&format!("href=\"/issues/{}\"", issue.as_str().unwrap())));
    let (_, email) = lab.human("noor", "admin").await;
    let other = lab.sign_in(&email).await;
    let theirs = page(&other).await;
    assert!(theirs.contains("1 agent of others works"));
    assert!(!theirs.contains("Round up") && !theirs.contains("Editing"));

    // Many of them stay within one page.
    sqlx::query(
        "INSERT INTO agent_sessions(workspace_id,connection_id,session_id,state,listener,last_seen,acked_seq,doing_verb,doing_object,sign_at)
         SELECT $1,$2,gen_random_uuid(),CASE WHEN n=150 THEN 'waiting_for_human' ELSE 'working' END,true,now(),0,'run',repeat('x',60),now()
         FROM generate_series(1,199) n",
    )
    .bind(lab.ws)
    .bind(desk.agent.id("connection_id"))
    .execute(&lab.pool)
    .await
    .unwrap();
    let many = page(&cookie).await;
    let first = many.split("<li>").nth(1).unwrap();
    assert!(first.contains("Waiting for you"), "{first}");
    assert!(many.matches("<li>").count() > 40);
}
