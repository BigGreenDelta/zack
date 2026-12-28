//! Only the push service is fake. The worker uses the runtime role.
use super::*;
use crate::{ServerConfig, webpush::Post, webpush::tests::Browser};
use axum::{
    body::{Body, to_bytes},
    http::HeaderMap,
};
use serde_json::json;
use sqlx::{PgPool, postgres::PgConnectOptions};
use std::sync::Mutex;
use tower::ServiceExt;
use zack_core::Core;
use zack_vault::VaultRoot;

#[derive(Default)]
struct Service {
    status: u16,
    taken: Vec<(HeaderMap, Bytes)>,
}
type Fake = Arc<Mutex<Service>>;
async fn take(State(fake): State<Fake>, headers: HeaderMap, body: Bytes) -> Response {
    let mut fake = fake.lock().unwrap();
    let status = fake.status;
    if status < 300 {
        fake.taken.push((headers, body));
    }
    (
        StatusCode::from_u16(status).unwrap(),
        [("retry-after", "90")],
    )
        .into_response()
}
struct Lab {
    app: Arc<App>,
    db: PgPool,
    me: Principal,
    other: Principal,
    agent: Principal,
    cookie: String,
    fake: Fake,
}
impl Lab {
    async fn new() -> Self {
        let url = std::env::var("DATABASE_URL").expect("push tests require PostgreSQL");
        let db = PgPool::connect(&url).await.unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        zack_core::run_migrations(&db, &path).await.unwrap();
        let slug = Id::new_v4().to_string();
        let me = zack_core::auth::bootstrap_workspace(&db, &slug, "Mara", "mara@example.test")
            .await
            .unwrap();
        let mut more = vec![];
        for (name, kind, owner) in [("Jonas", "human", None), ("Codex", "agent", Some(me.actor))] {
            let actor = sqlx::query_scalar(
                "INSERT INTO actors(workspace_id,name,handle,kind,owner_id) VALUES($1,$2,$2,$3,$4) RETURNING id",
            )
            .bind(me.workspace)
            .bind(name)
            .bind(kind)
            .bind(owner)
            .fetch_one(&db)
            .await
            .unwrap();
            let connection = sqlx::query_scalar(
                "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'test','test','') RETURNING id",
            )
            .bind(me.workspace)
            .bind(actor)
            .fetch_one(&db)
            .await
            .unwrap();
            more.push(Principal {
                actor,
                connection,
                ..me
            });
        }
        let fake = Fake::default();
        fake.lock().unwrap().status = 201;
        let api = Router::new()
            .route("/{*path}", routing::post(take))
            .with_state(fake.clone());
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut push = Post::new();
        push.to = Some(format!("http://{}", socket.local_addr().unwrap()));
        tokio::spawn(async move { axum::serve(socket, api).await.unwrap() });
        let runtime = url
            .parse::<PgConnectOptions>()
            .unwrap()
            .options([("role", "zack_runtime")]);
        let pool = PgPool::connect_with(runtime).await.unwrap();
        let core = Arc::new(Core::new(pool, Some(VaultRoot::new(1, [2; 32]))));
        let app = Arc::new(App {
            keys: crate::keys::KeyRing::new(core.root.as_ref()),
            home: Default::default(),
            limiter: Default::default(),
            mcp: Default::default(),
            taps: Default::default(),
            core,
            slack: crate::slack::Api::new(),
            push,
            config: ServerConfig {
                workspace: Some(me.workspace),
                ..Default::default()
            },
        });
        let mut lab = Self {
            app,
            db,
            me,
            other: more[0],
            agent: more[1],
            cookie: String::new(),
            fake,
        };
        lab.cookie = lab.session(me).await;
        lab
    }
    async fn session(&self, p: Principal) -> String {
        let family = Id::new_v4();
        let parts = [p.workspace, family, p.connection, Id::new_v4()];
        let bytes: Vec<u8> = parts.iter().flat_map(|id| *id.as_bytes()).collect();
        let session = self.app.keys.sign_token("zack_ws_", &bytes);
        sqlx::query("INSERT INTO token_families(workspace_id,id,connection_id,current_digest,expires_at) VALUES($1,$2,$3,$4,now()+interval '1 hour')")
            .bind(p.workspace).bind(family).bind(p.connection).bind(sha256(session.as_bytes()).as_slice())
            .execute(&self.db).await.unwrap();
        format!("zack_session={session}")
    }
    async fn call(&self, request: Request) -> (u16, String) {
        let reply = crate::html::routes()
            .with_state(self.app.clone())
            .oneshot(request)
            .await
            .unwrap();
        let status = reply.status().as_u16();
        let body = to_bytes(reply.into_body(), 50_000).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }
    async fn page(&self, cookie: &str) -> String {
        let request = Request::get(PATH)
            .header("cookie", cookie)
            .body(Body::empty());
        let (status, body) = self.call(request.unwrap()).await;
        assert_eq!(status, 200);
        assert!(body.len() < 15_000);
        body
    }
    /// Sends the form of the page with these fields.
    async fn press(&self, cookie: &str, fields: &[(&str, &str)]) -> (u16, String) {
        let page = self.page(cookie).await;
        let token = page.split("name=\"csrf\" value=\"").nth(1).unwrap();
        let mut body = format!("csrf={}", token.split('"').next().unwrap());
        for (name, value) in fields {
            let value = value.replace(':', "%3A").replace('/', "%2F");
            let _ = write!(body, "&{name}={value}");
        }
        let request = Request::post(PATH)
            .header("cookie", cookie)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(body));
        self.call(request.unwrap()).await
    }
    async fn switch_on(&self, cookie: &str, browser: &Browser) -> (u16, String) {
        let to = &browser.address;
        let (key, secret) = (b64(&to.key), b64(&to.secret));
        let fields = [
            ("action", "on"),
            ("endpoint", to.endpoint.as_str()),
            ("key", &key),
            ("secret", &secret),
        ];
        self.press(cookie, &fields).await
    }
    async fn op(&self, p: Principal, name: &str, input: Value) -> Value {
        let input = operation(name)
            .unwrap()
            .parse(input.to_string().as_bytes(), true)
            .unwrap();
        let envelope = zack_core::Envelope {
            input,
            idempotency_key: Some(Id::new_v4().to_string()),
        };
        let until = Deadline::now() + Duration::from_secs(12);
        match self.app.core.dispatch(p, envelope, until).await {
            Ok(Output::Public(value)) => value,
            Ok(_) => panic!("{name}: not public"),
            Err(e) => panic!("{name}: {e:?}"),
        }
    }
    async fn ask(&self, question: &str, issue: Option<Id>) -> Id {
        let id = Id::new_v4();
        let mut input = json!({"id":id,"to":self.me.actor,"question":question,"options":["Yes","No"],
            "deadline":Utc::now()+TimeDelta::hours(1)});
        if let Some(issue) = issue {
            input["issue"] = json!(issue);
        }
        self.op(self.agent, "request.ask", input).await;
        id
    }
    async fn issue(&self, by: Principal, title: &str, more: Value) -> Id {
        let id = Id::new_v4();
        let mut fields = json!({ "title": title });
        for (name, value) in more.as_object().unwrap() {
            fields[name] = value.clone();
        }
        let input = json!({"id":id,"mode":"commit","fields":fields});
        self.op(by, "issue.create", input).await;
        id
    }
    async fn sql(&self, sql: &str) {
        sqlx::query(sql)
            .bind(self.me.workspace)
            .execute(&self.db)
            .await
            .unwrap();
    }
    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(&format!(
            "SELECT count(*) FROM push_devices WHERE workspace_id=$1 AND {sql}"
        ))
        .bind(self.me.workspace)
        .fetch_one(&self.db)
        .await
        .unwrap()
    }
    /// Lets this many seconds pass for everything that happened so far.
    async fn pass(&self, seconds: u32) {
        for change in [
            "sync_log SET created_at=created_at",
            "audit_events SET created_at=created_at",
            "connections SET used_at=used_at",
            "push_devices SET told_at=told_at",
        ] {
            self.sql(&format!(
                "UPDATE {change}-interval '{seconds} seconds' WHERE workspace_id=$1"
            ))
            .await;
        }
    }
    /// Everything that is due a few seconds later goes out. Returns what the devices were told
    /// since the last time.
    async fn told(&self) -> Vec<Value> {
        self.pass(4).await;
        while tick(&self.app, self.me.workspace).await.unwrap() {}
        let said = std::mem::take(&mut *self.app.push.said.lock().unwrap());
        said.into_iter()
            .map(|m| m["notification"].clone())
            .collect()
    }
}
const PHONE: &str = "https://web.push.apple.com/phone";

#[tokio::test]
async fn nothing_is_sent_until_somebody_switches_it_on() {
    let lab = Lab::new().await;
    lab.ask("Before?", None).await;
    assert!(lab.told().await.is_empty());
    let page = lab.page(&lab.cookie).await;
    assert!(page.contains("data-push=\"") && page.contains("Home Screen"));
    assert!(!page.contains("On for this device"));

    // Its first message is a real one, sealed for this browser only.
    let phone = Browser::new(PHONE);
    let (status, _) = lab.switch_on(&lab.cookie, &phone).await;
    assert_eq!(status, 303);
    let (headers, body) = lab.fake.lock().unwrap().taken.remove(0);
    let message: Value = serde_json::from_str(&phone.read(&body)).unwrap();
    assert_eq!(message["web_push"], 8030);
    assert_eq!(message["notification"]["title"], "Notifications are on");
    let origin = &lab.app.core.public_origin;
    let to = format!("{origin}/notifications");
    assert_eq!(message["notification"]["navigate"], json!(to));
    assert_eq!(headers["content-encoding"], "aes128gcm");
    assert_eq!(headers["topic"].len(), 32);
    let pass = headers["authorization"].to_str().unwrap();
    let public = page.split("data-push=\"").nth(1).unwrap();
    assert!(pass.ends_with(&format!(", k={}", public.split('"').next().unwrap())));
    lab.told().await;

    // What happened before is not announced, what comes now is.
    assert!(lab.told().await.is_empty());
    assert!(lab.page(&lab.cookie).await.contains("On for this device"));
    let id = lab.ask("Ship it?", None).await;
    let told = lab.told().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["title"], "Ship it?");
    assert_eq!(told[0]["body"], "Question · From Codex");
    assert_eq!(told[0]["navigate"], json!(format!("{origin}/approve/{id}")));
    assert!(lab.told().await.is_empty(), "once is enough");

    let (status, _) = lab.press(&lab.cookie, &[("action", "off")]).await;
    assert_eq!(status, 303);
    lab.ask("After?", None).await;
    assert!(lab.told().await.is_empty());
}

#[tokio::test]
async fn private_work_is_announced_without_its_words() {
    let lab = Lab::new().await;
    lab.switch_on(&lab.cookie, &Browser::new(PHONE)).await;
    lab.told().await;
    let secret = lab
        .issue(lab.me, "Severance", json!({"scope":"private"}))
        .await;
    let open = lab.issue(lab.me, "Refund fails", json!({})).await;
    let words = |told: &[Value]| serde_json::to_string(told).unwrap();

    // The same question, once on the private issue and once on the open one.
    let hidden = Id::new_v4();
    sqlx::query("INSERT INTO requests(workspace_id,id,kind,state,requester_id,target_id,body) VALUES($1,$2,'ask','pending',$3,$4,'{\"type\":\"ask\",\"question\":\"Pay Jonas out?\"}')")
        .bind(lab.me.workspace).bind(hidden).bind(lab.agent.actor).bind(lab.me.actor).execute(&lab.db).await.unwrap();
    for (issue, public) in [(secret, false), (open, true)] {
        sqlx::query("UPDATE requests SET issue_id=$3 WHERE workspace_id=$1 AND id=$2")
            .bind(lab.me.workspace)
            .bind(hidden)
            .bind(issue)
            .execute(&lab.db)
            .await
            .unwrap();
        let mut tx = lab
            .app
            .scoped(lab.me.workspace, lab.me.actor)
            .await
            .unwrap();
        let viewer = Viewer::load(&mut tx, lab.me).await.unwrap();
        let needs = find_needs(&mut tx, &viewer, None, 10).await.unwrap().rows;
        let note = decide(&mut tx, lab.me.workspace, &needs[0], 1)
            .await
            .unwrap();
        let text = format!("{} {}", note.title, note.body);
        assert_eq!(text.contains("Pay Jonas out?"), public, "{text}");
        assert!(!text.contains("Severance"), "{text}");
    }

    // An issue that somebody else hands over, open and private.
    lab.issue(
        lab.other,
        "Write the notes",
        json!({"assignee":lab.me.actor}),
    )
    .await;
    let told = lab.told().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["title"], "Write the notes");
    assert!(told[0]["body"].as_str().unwrap().ends_with("is yours now"));
    assert!(!words(&told).contains("Severance"));
    // What this person does themselves is no news to them.
    lab.issue(lab.me, "My own", json!({"assignee":lab.me.actor}))
        .await;
    assert!(lab.told().await.is_empty());
}

#[tokio::test]
async fn only_what_still_waits_is_announced_and_many_become_one() {
    let lab = Lab::new().await;
    lab.switch_on(&lab.cookie, &Browser::new(PHONE)).await;
    lab.told().await;
    // Answered on the computer before the phone's turn came.
    let id = lab.ask("Quick one?", None).await;
    lab.op(
        lab.me,
        "request.answer",
        json!({"id":id,"expected":"1","reply":{"type":"answer","text":"Yes"}}),
    )
    .await;
    assert!(lab.told().await.is_empty());

    // Quiet hours hold everything back, and what waits after them comes together.
    lab.sql(
        "UPDATE actors SET slack_start='00:00',slack_end='23:59:59.999999' WHERE workspace_id=$1",
    )
    .await;
    for n in 0..5 {
        lab.ask(&format!("Question {n}?"), None).await;
    }
    assert!(lab.told().await.is_empty());
    lab.sql("UPDATE actors SET slack_start='00:00',slack_end='00:00' WHERE workspace_id=$1")
        .await;
    let told = lab.told().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["title"], "5 decisions wait for you");
    assert!(lab.told().await.is_empty());
}

#[tokio::test]
async fn a_push_service_that_fails_is_handled_by_what_it_says() {
    let lab = Lab::new().await;
    lab.switch_on(&lab.cookie, &Browser::new(PHONE)).await;
    lab.told().await;
    // Busy: later, and not lost.
    for busy in [429, 503] {
        lab.pass(120).await;
        lab.fake.lock().unwrap().status = busy;
        lab.ask("Still there?", None).await;
        lab.told().await;
        assert_eq!(
            lab.count("due_at>now()+interval '60 seconds' AND attempts=1")
                .await,
            1
        );
        lab.fake.lock().unwrap().status = 201;
        lab.sql("UPDATE push_devices SET due_at=now() WHERE workspace_id=$1")
            .await;
        assert_eq!(lab.told().await.len(), 1);
        assert_eq!(lab.count("attempts=0 AND reached_at IS NOT NULL").await, 1);
    }
    // Refused: the page says so, and nothing is sent again and again.
    lab.pass(120).await;
    lab.fake.lock().unwrap().status = 403;
    lab.ask("Refused?", None).await;
    assert_eq!(lab.told().await.len(), 1);
    assert!(lab.told().await.is_empty());
    assert!(lab.page(&lab.cookie).await.contains("did not arrive"));
    // Gone: forgotten.
    lab.pass(120).await;
    lab.fake.lock().unwrap().status = 410;
    lab.ask("Gone?", None).await;
    lab.told().await;
    assert_eq!(lab.count("true").await, 0);
    assert!(lab.page(&lab.cookie).await.contains("data-push=\""));
}

#[tokio::test]
async fn a_device_belongs_to_one_person_and_one_sign_in() {
    let lab = Lab::new().await;
    let theirs = lab.session(lab.other).await;
    lab.switch_on(&lab.cookie, &Browser::new(PHONE)).await;
    // Addresses inside our own network never get into the table.
    for bad in ["http://127.0.0.1/x", "https://postgres.internal/x"] {
        let (status, body) = lab.switch_on(&theirs, &Browser::new(bad)).await;
        assert_eq!(status, 400);
        assert!(body.contains("does not know how to reach"));
    }
    let mine: Id = sqlx::query_scalar("SELECT id FROM push_devices WHERE workspace_id=$1")
        .bind(lab.me.workspace)
        .fetch_one(&lab.db)
        .await
        .unwrap();
    // Somebody else can neither see it nor switch it off.
    let page = lab.page(&theirs).await;
    assert!(!page.contains(&mine.to_string()) && !page.contains(PHONE));
    lab.press(&theirs, &[("action", "off"), ("id", &mine.to_string())])
        .await;
    assert_eq!(lab.count("true").await, 1);
    // A form from another page is not taken.
    let request = Request::post(PATH)
        .header("cookie", &lab.cookie)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from("csrf=AAAA&action=off"));
    assert_eq!(lab.call(request.unwrap()).await.0, 403);
    let request = Request::post(PATH)
        .header("cookie", &lab.cookie)
        .header("origin", "https://elsewhere.test")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from("csrf=AAAA&action=off"));
    assert_eq!(lab.call(request.unwrap()).await.0, 403);
    assert_eq!(lab.count("true").await, 1);
    // The next person to use this browser takes its address over.
    lab.switch_on(&theirs, &Browser::new(PHONE)).await;
    assert_eq!(lab.count("true").await, 1);
    lab.told().await;
    lab.ask("For Mara only?", None).await;
    assert!(lab.told().await.is_empty());
    // Signing out ends it.
    lab.switch_on(&lab.cookie, &Browser::new("https://web.push.apple.com/b"))
        .await;
    lab.told().await;
    lab.sql("UPDATE connections SET revoked_at=now() WHERE workspace_id=$1")
        .await;
    lab.ask_as_signed_out().await;
    assert!(lab.told().await.is_empty());
    assert_eq!(lab.count("true").await, 0);
}
impl Lab {
    /// A question that arrives after every session ended. Core would not take it from here.
    async fn ask_as_signed_out(&self) {
        sqlx::query("UPDATE push_devices SET seen=0 WHERE workspace_id=$1")
            .bind(self.me.workspace)
            .execute(&self.db)
            .await
            .unwrap();
    }
}

/// The desktop app of this person asks for news and says how long nobody touched it.
async fn app_says(lab: &Lab, idle: u32) {
    let request = Request::get("/api/v1/sync?since=0")
        .header("cookie", &lab.cookie)
        .header("x-zack-idle", idle.to_string());
    let reply = crate::sync::routes()
        .with_state(lab.app.clone())
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(reply.status(), 200);
}
async fn with_phone() -> Lab {
    let lab = Lab::new().await;
    lab.switch_on(&lab.cookie, &Browser::new(PHONE)).await;
    lab.told().await;
    lab
}

#[tokio::test]
async fn the_phone_rings_at_once_for_somebody_who_is_away() {
    let lab = with_phone().await;
    // The app is open. Nobody has touched it for five minutes.
    app_says(&lab, 300).await;
    lab.ask("Anyone?", None).await;
    assert!(
        !tick(&lab.app, lab.me.workspace).await.unwrap(),
        "the app gets a moment to say that somebody is there"
    );
    assert_eq!(lab.told().await.len(), 1);
}
#[tokio::test]
async fn the_phone_stays_quiet_for_somebody_who_answers_at_the_computer() {
    let lab = with_phone().await;
    app_says(&lab, 5).await;
    let id = lab.ask("Now?", None).await;
    // Another person hands over an issue. The app shows that too.
    let mine = json!({"assignee":lab.me.actor});
    lab.issue(lab.other, "Look at this", mine).await;
    assert!(lab.told().await.is_empty());
    lab.pass(60).await;
    assert!(lab.told().await.is_empty());
    let input = json!({"id":id,"expected":"1","reply":{"type":"answer","text":"Yes"}});
    lab.op(lab.me, "request.answer", input).await;
    app_says(&lab, 0).await;
    lab.pass(118).await;
    app_says(&lab, 0).await;
    assert!(lab.told().await.is_empty());
}
#[tokio::test]
async fn the_phone_rings_after_two_minutes_without_an_answer() {
    let lab = with_phone().await;
    app_says(&lab, 5).await;
    lab.ask("Did you see this?", None).await;
    lab.pass(110).await;
    // Still working in the app, only not on this.
    app_says(&lab, 0).await;
    assert!(lab.told().await.is_empty());
    lab.pass(6).await;
    app_says(&lab, 0).await;
    let told = lab.told().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["title"], "Did you see this?");
    assert!(lab.told().await.is_empty(), "once is enough");
}
#[tokio::test]
async fn two_devices_ring_together_and_stay_quiet_together() {
    let lab = with_phone().await;
    let tablet = Principal {
        connection: sqlx::query_scalar("INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'test','test','') RETURNING id")
            .bind(lab.me.workspace).bind(lab.me.actor).fetch_one(&lab.db).await.unwrap(),
        ..lab.me
    };
    let cookie = lab.session(tablet).await;
    sqlx::query("UPDATE connections SET scopes=(SELECT scopes FROM connections WHERE workspace_id=$1 AND id=$3) WHERE workspace_id=$1 AND id=$2")
        .bind(lab.me.workspace).bind(tablet.connection).bind(lab.me.connection).execute(&lab.db).await.unwrap();
    lab.switch_on(&cookie, &Browser::new("https://fcm.googleapis.com/tablet"))
        .await;
    lab.told().await;
    lab.ask("Both?", None).await;
    assert_eq!(lab.told().await.len(), 2);
    app_says(&lab, 1).await;
    let id = lab.ask("Neither?", None).await;
    assert!(lab.told().await.is_empty());
    // An answer on one device also ends it for the other.
    let input = json!({"id":id,"expected":"1","reply":{"type":"answer","text":"Yes"}});
    lab.op(tablet, "request.answer", input).await;
    lab.pass(120).await;
    assert!(lab.told().await.is_empty());
}

#[tokio::test]
async fn a_device_is_forgotten_with_its_sign_in() {
    // One answer for the page and for the phone, whatever ended the sign-in.
    for (what, end) in [
        (
            "removed person",
            "INSERT INTO removed_logins(workspace_id,email) VALUES($1,'MARA@example.test')",
        ),
        (
            "switched off person",
            "UPDATE actors SET enabled=false WHERE workspace_id=$1 AND kind='human'",
        ),
        (
            "revoked connection",
            "UPDATE connections SET revoked_at=now() WHERE workspace_id=$1",
        ),
        (
            "revoked session",
            "UPDATE token_families SET revoked_at=now() WHERE workspace_id=$1",
        ),
        (
            "expired session",
            "UPDATE token_families SET expires_at=now()-interval '1 second' WHERE workspace_id=$1",
        ),
    ] {
        let lab = with_phone().await;
        lab.ask("Still for me?", None).await;
        lab.sql(end).await;
        assert!(lab.told().await.is_empty(), "{what}");
        assert_eq!(lab.count("true").await, 0, "{what}");
        let request = Request::get(PATH).header("cookie", &lab.cookie);
        let (_, page) = lab.call(request.body(Body::empty()).unwrap()).await;
        assert!(page.contains("Sign in to Zack"), "{what}");
    }
}

#[tokio::test]
async fn one_message_and_then_two_quiet_minutes() {
    let lab = with_phone().await;
    lab.ask("First?", None).await;
    let told = lab.told().await;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["body"], "Question · From Codex");
    // An agent that asks and asks rings once more, and only for what still waits then.
    let mut asked = vec![];
    for n in 0..10 {
        asked.push(lab.ask(&format!("More {n}?"), None).await);
        assert!(lab.told().await.is_empty());
    }
    for id in &asked[..7] {
        let input = json!({"id":id,"expected":"1","reply":{"type":"answer","text":"Yes"}});
        lab.op(lab.me, "request.answer", input).await;
    }
    lab.pass(120).await;
    let told = lab.told().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["title"], "4 decisions wait for you");
    assert!(lab.told().await.is_empty());
    // One alone says what it is, and how many there are.
    lab.ask("Last?", None).await;
    lab.pass(120).await;
    let told = lab.told().await;
    assert_eq!(told[0]["title"], "Last?");
    assert_eq!(told[0]["body"], "Question · From Codex · 5 wait for you");
}

#[tokio::test]
async fn a_test_goes_out_once_in_ten_seconds_and_holds_nothing_back() {
    let lab = Lab::new().await;
    let sent = || lab.app.push.said.lock().unwrap().len();
    // Switching it on is the first test.
    lab.switch_on(&lab.cookie, &Browser::new(PHONE)).await;
    assert_eq!(sent(), 1);
    for _ in 0..12 {
        let (status, body) = lab.press(&lab.cookie, &[("action", "test")]).await;
        assert_eq!(status, 429);
        assert!(body.contains("One test every ten seconds"));
    }
    let (status, body) = lab.switch_on(&lab.cookie, &Browser::new(PHONE)).await;
    assert_eq!(status, 200);
    assert!(body.contains("On for this device"));
    assert_eq!(sent(), 1);
    lab.told().await;
    lab.ask("At once?", None).await;
    assert_eq!(lab.told().await.len(), 1);
}

#[test]
fn one_line_for_a_lock_screen() {
    assert_eq!(line("  a\n\n\tb\u{7}c ", 10), "a b c");
    assert_eq!(line("äöü äöü", 5), "äöü ä…");
    assert_eq!(line("abc ", 3), "abc");
}
