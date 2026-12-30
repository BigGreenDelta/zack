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
        let ws: Id = sqlx::query_scalar(
            "INSERT INTO workspaces(slug) VALUES('test-'||gen_random_uuid()) RETURNING id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        let mut more: Vec<Principal> = vec![];
        for (name, kind, role, email) in [
            ("Mara", "human", "owner", Some("mara@example.test")),
            ("Jonas", "human", "member", None),
            ("Codex", "agent", "member", None),
        ] {
            let owner = (kind == "agent").then(|| more[0].actor);
            let actor = sqlx::query_scalar(
                "INSERT INTO actors(workspace_id,name,handle,kind,role,owner_id,verified_email) VALUES($1,$2,$2,$3,$4,$5,$6) RETURNING id",
            )
            .bind(ws)
            .bind(name)
            .bind(kind)
            .bind(role)
            .bind(owner)
            .bind(email)
            .fetch_one(&db)
            .await
            .unwrap();
            let connection = sqlx::query_scalar(
                "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'test','test','') RETURNING id",
            )
            .bind(ws)
            .bind(actor)
            .fetch_one(&db)
            .await
            .unwrap();
            more.push(Principal {
                workspace: ws,
                actor,
                connection,
                private: true,
            });
        }
        let me = more.remove(0);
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
            relay: crate::road::relay::Relay::new(
                core.pool.clone(),
                None,
                "http://127.0.0.1/road/",
            )
            .unwrap(),
            computers: Default::default(),
            over: tokio::sync::broadcast::Sender::new(16),
            keys: crate::keys::KeyRing::new(core.root.as_ref()),
            home: Default::default(),
            help: Default::default(),
            limiter: Default::default(),
            mcp: Default::default(),
            taps: Default::default(),
            core,
            calls: crate::calls::Desk::new(None),
            hub: crate::hub::Hub::new(None),
            web: None,
            folders: crate::folders::computer::Desk::default(),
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
        assert!(body.len() < PAGE_LIMIT);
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
            .header("sec-fetch-site", "same-origin")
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
    async fn ask(&self, question: &str) -> Id {
        let id = Id::new_v4();
        let input = json!({"id":id,"to":self.me.actor,"question":question,"options":["Yes","No"],
            "deadline":Utc::now()+TimeDelta::hours(1)});
        self.op(self.agent, "request.ask", input).await;
        id
    }
    async fn answer(&self, id: Id) {
        let input = json!({"id":id,"expected":"1","reply":{"type":"answer","text":"Yes"}});
        self.op(self.me, "request.answer", input).await;
    }
    async fn sql(&self, sql: &str) {
        sqlx::query(sql)
            .bind(self.me.workspace)
            .execute(&self.db)
            .await
            .unwrap();
    }
    async fn devices(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM push_devices WHERE workspace_id=$1")
            .bind(self.me.workspace)
            .fetch_one(&self.db)
            .await
            .unwrap()
    }
    /// The pause after a message is over.
    async fn later(&self) {
        self.sql("UPDATE push_devices SET due_at=now() WHERE workspace_id=$1")
            .await;
    }
    /// One look at every device. Returns the title and the second line of what was sent.
    async fn told(&self) -> Vec<(String, String)> {
        tick(&self.app, self.me.workspace).await.unwrap();
        let said = std::mem::take(&mut *self.app.push.said.lock().unwrap());
        let text = |m: &Value, name: &str| m["notification"][name].as_str().unwrap().to_owned();
        said.iter()
            .map(|m| (text(m, "title"), text(m, "body")))
            .collect()
    }
    /// With a phone that is switched on.
    async fn with_phone() -> Self {
        let lab = Self::new().await;
        let (status, body) = lab.switch_on(&lab.cookie, &Browser::new(PHONE)).await;
        assert_eq!(status, 303, "{body}");
        lab.told().await;
        lab
    }
}
const PHONE: &str = "https://web.push.apple.com/phone";
fn pair(title: &str, body: &str) -> Vec<(String, String)> {
    vec![(title.into(), body.into())]
}

#[tokio::test]
async fn a_phone_rings_only_while_it_is_switched_on() {
    let lab = Lab::new().await;
    lab.ask("Before?").await;
    assert!(lab.told().await.is_empty());
    let page = lab.page(&lab.cookie).await;
    let phone = Browser::new(PHONE);
    assert_eq!(lab.switch_on(&lab.cookie, &phone).await.0, 303);

    // The first message is a real one, sealed for this browser only.
    let (headers, body) = lab.fake.lock().unwrap().taken.remove(0);
    let message: Value = serde_json::from_str(&phone.read(&body)).unwrap();
    assert_eq!(message["web_push"], 8030);
    assert_eq!(message["notification"]["title"], "Notifications are on");
    assert_eq!(headers["content-encoding"], "aes128gcm");
    let pass = headers["authorization"].to_str().unwrap();
    let public = page.split("data-push=\"").nth(1).unwrap();
    assert!(pass.ends_with(&format!(", k={}", public.split('"').next().unwrap())));
    lab.told().await;

    // What waited before is not announced, what comes now is, once and without its words.
    assert!(lab.told().await.is_empty());
    assert!(lab.page(&lab.cookie).await.contains("On for this device"));
    lab.ask("SECRET plan?").await;
    assert_eq!(
        lab.told().await,
        pair("Codex needs you", "Question · 2 waiting")
    );
    lab.later().await;
    assert!(lab.told().await.is_empty());

    // Another try within ten seconds sends nothing.
    let again = lab.switch_on(&lab.cookie, &Browser::new(PHONE)).await;
    assert_eq!(again.0, 400);
    assert!(lab.told().await.is_empty());
    assert_eq!(lab.press(&lab.cookie, &[("action", "off")]).await.0, 303);
    lab.ask("After?").await;
    assert!(lab.told().await.is_empty());
}

/// The push service is somebody else's, so it does not even hear that there is a report or an answer.
#[tokio::test]
async fn feedback_rings_nowhere() {
    let lab = Lab::with_phone().await;
    lab.later().await;
    let report = json!({"id": Id::new_v4(), "kind": "bug", "text": "It jumps.", "agreed": true});
    let card = lab.op(lab.other, "feedback.send", report).await;
    assert_eq!(card["to"], json!(lab.me.actor));
    assert!(lab.told().await.is_empty());
    // It is there, and it is not counted either.
    let page = lab.call(
        Request::get("/")
            .header("cookie", &lab.cookie)
            .body(Body::empty())
            .unwrap(),
    );
    assert!(page.await.1.contains("It jumps."));
    lab.ask("SECRET plan?").await;
    assert_eq!(lab.told().await, pair("Codex needs you", "Question"));
}

#[tokio::test]
async fn many_questions_ring_once_in_two_minutes() {
    let lab = Lab::with_phone().await;
    lab.ask("First?").await;
    assert_eq!(lab.told().await, pair("Codex needs you", "Question"));
    let mut asked = vec![];
    for n in 0..5 {
        asked.push(lab.ask(&format!("More {n}?")).await);
        assert!(lab.told().await.is_empty());
    }
    lab.answer(asked[0]).await;
    lab.later().await;
    assert_eq!(lab.told().await, pair("5 decisions wait for you", ""));
    // Answered before its turn came.
    lab.later().await;
    let id = lab.ask("Quick one?").await;
    lab.answer(id).await;
    assert!(lab.told().await.is_empty());
}

/// The card, its buttons and the message, while the agent gets the English answer it knows.
#[tokio::test]
async fn a_card_of_zack_is_german_for_a_german_reader() {
    let lab = Lab::with_phone().await;
    lab.sql("UPDATE actors SET digest_language='de-DE' WHERE workspace_id=$1")
        .await;
    let id = Id::new_v4();
    let input = json!({"id":id,"to":lab.me.actor,"options":["Go on at 14:20","Leave it"],
        "question":"Codex on Mac mini reached its usage limit until 14:20.",
        "deadline":Utc::now()+TimeDelta::hours(1)});
    lab.op(lab.agent, "request.ask", input).await;
    assert_eq!(lab.told().await, pair("Codex braucht dich", "Frage"));

    let path = format!("/approve/{id}");
    let request = Request::get(&path)
        .header("cookie", &lab.cookie)
        .header("accept-language", "de")
        .body(Body::empty());
    let (status, page) = lab.call(request.unwrap()).await;
    assert_eq!(status, 200);
    for words in [
        "<h1>Codex auf Mac mini ist bis 14:20 am Nutzungslimit.</h1>",
        ">Ab 14:20 weitermachen</button>",
        ">Liegen lassen</button>",
    ] {
        assert!(page.contains(words), "{words}: {page}");
    }
    let hidden = |name: &str| {
        let rest = page.split(&format!("name=\"{name}\" value=\"")).nth(1);
        rest.unwrap().split('"').next().unwrap().to_owned()
    };
    let (csrf, rev) = (hidden("csrf"), hidden("rev"));
    let request = Request::post(&path)
        .header("cookie", &lab.cookie)
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(format!(
            "csrf={csrf}&rev={rev}&action=option%3A0"
        )));
    let (status, page) = lab.call(request.unwrap()).await;
    assert_eq!(status, 303, "{page}");
    let said: String = sqlx::query_scalar("SELECT outcome->>'text' FROM requests WHERE id=$1")
        .bind(id)
        .fetch_one(&lab.db)
        .await
        .unwrap();
    assert_eq!(said, "Go on at 14:20");
}

/// Nobody is assigned, and it is accepted on the page of the issue.
#[tokio::test]
async fn finished_work_rings_and_opens_its_issue() {
    let lab = Lab::with_phone().await;
    let id = Id::new_v4();
    let input = json!({"id":id,"mode":"commit","fields":{"title":"SECRET plan"}});
    lab.op(lab.me, "issue.create", input).await;
    let input = json!({"id":id,"expected":"1","status":"in_review"});
    lab.op(lab.me, "issue.transition", input).await;
    tick(&lab.app, lab.me.workspace).await.unwrap();
    let said = std::mem::take(&mut *lab.app.push.said.lock().unwrap());
    let [message] = &said[..] else {
        panic!("{said:?}")
    };
    let message = message.to_string();
    assert!(message.contains("Finished work") && !message.contains("SECRET"));
    assert!(message.contains(&format!("/issues/{id}")), "{message}");
}

#[tokio::test]
async fn a_push_service_that_fails_is_handled_by_what_it_says() {
    let lab = Lab::with_phone().await;
    // Busy: later, and not lost.
    lab.fake.lock().unwrap().status = 503;
    lab.ask("Still there?").await;
    assert_eq!(lab.told().await.len(), 1);
    assert!(lab.told().await.is_empty());
    lab.fake.lock().unwrap().status = 201;
    lab.later().await;
    assert_eq!(lab.told().await.len(), 1);
    lab.later().await;
    assert!(lab.told().await.is_empty());
    // Gone: forgotten, and the page says that it is off.
    lab.fake.lock().unwrap().status = 410;
    lab.ask("Gone?").await;
    lab.told().await;
    assert_eq!(lab.devices().await, 0);
    assert!(lab.page(&lab.cookie).await.contains("data-push=\""));
}

/// Somebody sees every device that rings for them from any browser of theirs, and ends one from there.
#[tokio::test]
async fn every_device_is_listed_and_ends_from_anywhere() {
    let lab = Lab::with_phone().await;
    let here: Id = sqlx::query_scalar(
        "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'Browser on Linux','zack-web','') RETURNING id",
    )
    .bind(lab.me.workspace)
    .bind(lab.me.actor)
    .fetch_one(&lab.db)
    .await
    .unwrap();
    let laptop = lab
        .session(Principal {
            connection: here,
            ..lab.me
        })
        .await;
    let phone = format!("name=\"connection\" value=\"{}\"", lab.me.connection);
    let page = lab.page(&laptop).await;
    assert!(
        page.contains(&phone) && page.contains("data-push=\""),
        "{page}"
    );
    // Nobody else sees it or ends it.
    let theirs = lab.session(lab.other).await;
    assert!(!lab.page(&theirs).await.contains(&phone));
    let id = lab.me.connection.to_string();
    let press = [("action", "off"), ("connection", &*id)];
    lab.press(&theirs, &press).await;
    assert_eq!(lab.devices().await, 1);
    // Twice is as good as once.
    for _ in 0..2 {
        assert_eq!(lab.press(&laptop, &press).await.0, 303);
        assert_eq!(lab.devices().await, 0);
    }
    let told: Vec<String> = sqlx::query_scalar(
        "SELECT op FROM audit_events WHERE workspace_id=$1 AND op LIKE 'push.%' ORDER BY sync_seq",
    )
    .bind(lab.me.workspace)
    .fetch_all(&lab.db)
    .await
    .unwrap();
    assert_eq!(told, ["push.on", "push.off"]);
}

#[tokio::test]
async fn a_device_belongs_to_one_person() {
    let lab = Lab::with_phone().await;
    let theirs = lab.session(lab.other).await;
    // Addresses inside our own network are never called.
    for bad in ["http://127.0.0.1/x", "https://postgres.internal/x"] {
        assert_eq!(lab.switch_on(&theirs, &Browser::new(bad)).await.0, 400);
    }
    lab.press(&theirs, &[("action", "off")]).await;
    assert_eq!(lab.devices().await, 1);
    let form = Request::post(PATH)
        .header("cookie", &lab.cookie)
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from("csrf=AAAA&action=off"));
    assert_eq!(lab.call(form.unwrap()).await.0, 403);
    assert_eq!(lab.devices().await, 1);
    // The next person to use this browser takes its address over.
    assert_eq!(lab.switch_on(&theirs, &Browser::new(PHONE)).await.0, 303);
    lab.told().await;
    lab.ask("For Mara only?").await;
    assert!(lab.told().await.is_empty());
    assert_eq!(lab.devices().await, 1);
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
        let lab = Lab::with_phone().await;
        lab.ask("Still for me?").await;
        lab.sql(end).await;
        assert!(lab.told().await.is_empty(), "{what}");
        assert_eq!(lab.devices().await, 0, "{what}");
        let request = Request::get(PATH).header("cookie", &lab.cookie);
        let (_, page) = lab.call(request.body(Body::empty()).unwrap()).await;
        assert!(page.contains("Sign in to Zack"), "{what}");
    }
}
