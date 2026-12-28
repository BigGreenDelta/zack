//! The first owner and everybody after: links, roles and removal, and every way to abuse them.
//! Each test owns a database, because a first start happens once per database. Needs a
//! `DATABASE_URL` that may create databases.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use serde_json::{Value, json};
use sqlx::{
    PgPool, Row,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{path::Path, process::Stdio, sync::Arc, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tower::ServiceExt;
use zack_core::Core;
use zack_proto::Id;
use zack_server::{
    ServerConfig, auth::proof_message, build_router_with, html::PAGE_LIMIT, keys, people,
};
use zack_vault::VaultRoot;

const ORIGIN: &str = "http://127.0.0.1:3000";
const VERIFIER: &str = "a-pkce-verifier-of-sufficient-length-0123456789";
const DEVICE: &str = "urn:ietf:params:oauth:grant-type:device_code";
const FORM: &str = "application/x-www-form-urlencoded";

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}
impl Res {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |v| v.to_str().unwrap())
    }
    #[track_caller]
    fn is(self, status: u16) -> Self {
        assert_eq!(self.status.as_u16(), status, "{}", self.body);
        self
    }
    #[track_caller]
    fn says(self, text: &str) -> Self {
        assert!(self.body.contains(text), "no {text:?} in {}", self.body);
        self
    }
    fn cookie(&self, name: &str) -> String {
        self.headers
            .get_all("set-cookie")
            .iter()
            .map(|v| v.to_str().unwrap().split(';').next().unwrap())
            .find(|v| v.starts_with(name))
            .unwrap_or_else(|| panic!("no cookie {name}: {}", self.body))
            .into()
    }
    fn hidden(&self, name: &str) -> String {
        let start = format!("name=\"{name}\" value=\"");
        let at = self.body.find(&start).expect(name) + start.len();
        self.body[at..].split('"').next().unwrap().into()
    }
    /// What the address field is filled with.
    fn hidden_email(&self) -> String {
        let field = self.body.split("name=\"email\"").nth(1).expect("a field");
        let value = field.split("value=\"").nth(1).expect("a value");
        value.split('"').next().unwrap().into()
    }
    /// The path of the link that the page shows once.
    fn link(&self) -> String {
        let start = format!("{ORIGIN}/join/");
        let at = self.body.find(&start).expect("a link") + ORIGIN.len();
        self.body[at..].split(['<', '"']).next().unwrap().into()
    }
}

struct Lab {
    router: Router,
    pool: PgPool,
    admin: String,
    database: String,
    ws: Id,
}
/// An empty database of its own, migrated, and the login that prepares fixtures.
async fn database() -> (String, String, PgPool) {
    let admin = std::env::var("DATABASE_URL").expect("live DATABASE_URL");
    let name = format!("zack_people_{}", Id::new_v4().simple());
    let root = PgPool::connect(&admin).await.unwrap();
    // Two at once would fight over the template.
    let mut one = root.acquire().await.unwrap();
    sqlx::query("SELECT pg_advisory_lock(40)")
        .execute(&mut *one)
        .await
        .unwrap();
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&mut *one)
        .await
        .unwrap();
    let options = admin.parse::<PgConnectOptions>().unwrap().database(&name);
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(options)
        .await
        .unwrap();
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    zack_core::run_migrations(&pool, &migrations).await.unwrap();
    sqlx::query("SELECT pg_advisory_unlock(40)")
        .execute(&mut *one)
        .await
        .unwrap();
    (admin, name, pool)
}
impl Lab {
    async fn new() -> Self {
        Self::with(ServerConfig::default(), false).await
    }
    async fn with(config: ServerConfig, dev: bool) -> Self {
        let (admin, database, pool) = database().await;
        let runtime = admin
            .parse::<PgConnectOptions>()
            .unwrap()
            .database(&database)
            .options([("role", "zack_runtime")]);
        let runtime = PgPoolOptions::new()
            .max_connections(6)
            .connect_with(runtime)
            .await
            .unwrap();
        // The login that serves requests finds its workspace on its own.
        let ws = people::home(&runtime).await.unwrap().expect("a workspace");
        let mut core = Core::new(runtime, Some(VaultRoot::new(1, [42; 32])));
        core.public_origin = ORIGIN.into();
        core.dev_mode = dev;
        let config = ServerConfig {
            workspace: Some(ws),
            ..config
        };
        Self {
            router: build_router_with(Arc::new(core), config),
            pool,
            admin,
            database,
            ws,
        }
    }
    async fn done(self) {
        let Self {
            router,
            pool,
            admin,
            database,
            ..
        } = self;
        drop(router);
        pool.close().await;
        let root = PgPool::connect(&admin).await.unwrap();
        sqlx::query(&format!("DROP DATABASE {database} WITH (FORCE)"))
            .execute(&root)
            .await
            .unwrap();
    }
    async fn send(&self, request: Request<Body>) -> Res {
        let mut request = request;
        let peer: std::net::SocketAddr = "127.0.0.1:40000".parse().unwrap();
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(peer));
        let reply = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = reply.into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        Res {
            status: parts.status,
            headers: parts.headers,
            body: String::from_utf8(body.to_vec()).unwrap(),
        }
    }
    async fn get(&self, path: &str, cookie: &str) -> Res {
        let request = Request::get(path).header(header::COOKIE, cookie);
        self.send(request.body(Body::empty()).unwrap()).await
    }
    async fn submit(&self, path: &str, cookie: &str, fields: &[(&str, &str)]) -> Res {
        self.submit_from(path, cookie, fields, "null", "same-origin")
            .await
    }
    async fn submit_from(
        &self,
        path: &str,
        cookie: &str,
        fields: &[(&str, &str)],
        origin: &str,
        site: &str,
    ) -> Res {
        let request = Request::post(path)
            .header(header::CONTENT_TYPE, FORM)
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, origin)
            .header("sec-fetch-site", site);
        self.send(request.body(Body::from(form(fields))).unwrap())
            .await
    }
    async fn start_link(&self) -> String {
        let link = people::start_link(&self.runtime().await, ORIGIN, self.ws)
            .await
            .unwrap()
            .expect("nobody is here yet");
        link.strip_prefix(ORIGIN).unwrap().into()
    }
    async fn runtime(&self) -> PgPool {
        let options = self
            .admin
            .parse::<PgConnectOptions>()
            .unwrap()
            .database(&self.database)
            .options([("role", "zack_runtime")]);
        PgPoolOptions::new()
            .max_connections(6)
            .connect_with(options)
            .await
            .unwrap()
    }
    /// Opens a link as a new browser and sends its form.
    async fn join(&self, path: &str, fields: &[(&str, &str)]) -> Res {
        let page = self.get(path, "").await.is(200);
        self.join_from(&page, path, fields).await
    }
    async fn join_from(&self, page: &Res, path: &str, fields: &[(&str, &str)]) -> Res {
        let csrf = page.hidden("csrf");
        let mut all = vec![("csrf", csrf.as_str()), ("action", "join")];
        all.extend_from_slice(fields);
        self.submit(path, &page.cookie("zack_pre"), &all).await
    }
    async fn owner(&self) -> String {
        let path = self.start_link().await;
        let fields = [("name", "Mara"), ("email", "Mara@Example.test")];
        self.join(&path, &fields)
            .await
            .is(303)
            .cookie("zack_session")
    }
    /// One form of the people pages, with a fresh token from the page itself.
    async fn act(&self, path: &str, cookie: &str, fields: &[(&str, &str)]) -> Res {
        let csrf = self.get(path, cookie).await.is(200).hidden("csrf");
        let mut all = vec![("csrf", csrf.as_str())];
        all.extend_from_slice(fields);
        self.submit(path, cookie, &all).await
    }
    async fn invite(&self, cookie: &str, name: &str, role: &str, email: &str) -> String {
        let fields = [
            ("action", "invite"),
            ("name", name),
            ("role", role),
            ("email", email),
        ];
        self.act("/people", cookie, &fields).await.is(200).link()
    }
    /// Invites somebody and joins as them, in a browser of their own.
    async fn colleague(&self, owner: &str, name: &str, role: &str) -> (Id, String) {
        let path = self.invite(owner, name, role, "").await;
        let email = format!("{}@example.test", name.to_lowercase());
        let cookie = self
            .join(&path, &[("email", &email)])
            .await
            .is(303)
            .cookie("zack_session");
        (self.person(name).await, cookie)
    }
    async fn person(&self, name: &str) -> Id {
        sqlx::query_scalar("SELECT id FROM actors WHERE name=$1 AND kind='human'")
            .bind(name)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }
    async fn exec(&self, sql: &str) {
        sqlx::query(sql).execute(&self.pool).await.unwrap();
    }
    async fn ask_device(&self, key: &Ed25519KeyPair) -> Res {
        let challenge = keys::b64(&keys::sha256(VERIFIER.as_bytes()));
        let key = keys::b64(key.public_key().as_ref());
        let fields = [
            ("client_id", "zack-cli"),
            ("label", "laptop"),
            ("proof_public_key", &key),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ];
        let request = Request::post("/oauth/device/code").header(header::CONTENT_TYPE, FORM);
        self.send(request.body(Body::from(form(&fields))).unwrap())
            .await
    }
    /// The whole device grant of one agent of this person.
    async fn agent(&self, cookie: &str) -> Agent {
        let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(bytes.as_ref()).unwrap();
        let asked = self.ask_device(&key).await.is(200).json();
        let path = card_of(&asked);
        let typed = asked["user_code"].as_str().unwrap();
        self.act(&path, cookie, &[("action", "approve"), ("code", typed)])
            .await
            .is(303);
        let code = asked["device_code"].as_str().unwrap();
        let body = form(&[
            ("grant_type", DEVICE),
            ("client_id", "zack-cli"),
            ("device_code", code),
            ("code_verifier", VERIFIER),
        ]);
        let tokens = self
            .proven(&key, "/oauth/token", FORM, body, "", "")
            .await
            .is(200)
            .json();
        Agent { key, tokens }
    }
    async fn proven(
        &self,
        key: &Ed25519KeyPair,
        target: &str,
        kind: &str,
        body: String,
        token: &str,
        bearer: &str,
    ) -> Res {
        let (time, nonce) = (
            chrono::Utc::now().timestamp().to_string(),
            keys::b64(&keys::random::<16>()),
        );
        let message = proof_message("POST", target, body.as_bytes(), token, &time, &nonce);
        let mut request = Request::post(target)
            .header(header::CONTENT_TYPE, kind)
            .header("x-zack-timestamp", time)
            .header("x-zack-nonce", nonce)
            .header(
                "x-zack-proof",
                keys::b64(key.sign(message.as_bytes()).as_ref()),
            );
        if !bearer.is_empty() {
            request = request
                .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
                .header("idempotency-key", format!("people-{}", Id::new_v4()));
        }
        self.send(request.body(Body::from(body)).unwrap()).await
    }
    async fn op(&self, agent: &Agent, name: &str, input: Value) -> Res {
        let token = agent.token();
        let target = format!("/api/v1/op/{name}");
        self.proven(
            &agent.key,
            &target,
            "application/json",
            input.to_string(),
            token,
            token,
        )
        .await
    }
    /// An operation of somebody who is signed in in a browser.
    async fn own_op(&self, cookie: &str, name: &str, input: Value) -> Res {
        let request = Request::post(format!("/api/v1/op/{name}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, ORIGIN)
            .header("sec-fetch-site", "same-origin")
            .header("idempotency-key", format!("people-{}", Id::new_v4()));
        self.send(request.body(Body::from(input.to_string())).unwrap())
            .await
    }
    /// Everything that could tell whether somebody changed the people of this server.
    async fn roster(&self) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT concat_ws(' ',name,role,enabled,verified_email,rev) FROM actors WHERE kind='human'
             UNION ALL SELECT concat_ws(' ','invite',actor_id,revoked_at,accepted_at) FROM invites ORDER BY 1",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }
}
struct Agent {
    key: Ed25519KeyPair,
    tokens: Value,
}
impl Agent {
    fn token(&self) -> &str {
        self.tokens["access_token"].as_str().unwrap()
    }
}

/// The path of the page where this request is approved, as the asking computer shows it.
fn card_of(asked: &Value) -> String {
    let link = asked["verification_uri_complete"].as_str().unwrap();
    link.strip_prefix(ORIGIN).unwrap().into()
}
fn form(fields: &[(&str, &str)]) -> String {
    let escape = |text: &str| -> String {
        text.bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(b).to_string()
                }
                b => format!("%{b:02X}"),
            })
            .collect()
    };
    let pairs = fields
        .iter()
        .map(|(k, v)| format!("{}={}", escape(k), escape(v)));
    pairs.collect::<Vec<_>>().join("&")
}
#[track_caller]
fn check_page(name: &str, page: &Res) {
    assert!(page.body.len() < PAGE_LIMIT, "{name}: {}", page.body.len());
    let low = page.body.to_lowercase();
    for bad in ["<script", "javascript:", " onclick", " onload", "<img"] {
        assert!(!low.contains(bad), "{name} contains {bad}");
    }
    assert_eq!(page.header("cache-control"), "no-store", "{name}");
    assert_eq!(page.header("referrer-policy"), "no-referrer", "{name}");
    assert_eq!(page.header("x-frame-options"), "DENY", "{name}");
}
const GONE: &str = "This link does not work";
const ME: [(&str, &str); 2] = [("name", "Mara"), ("email", "mara@example.test")];

// The first owner

#[tokio::test]
async fn whoever_opens_the_start_link_is_the_owner() {
    let lab = Lab::new().await;
    let path = lab.start_link().await;
    let page = lab.get(&path, "").await.is(200);
    check_page("start", &page);
    let done = lab.join_from(&page, &path, &ME).await.is(303);
    assert_eq!(done.header("location"), "/download");
    let set = done.header("set-cookie");
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax"));
    let cookie = done.cookie("zack_session");
    lab.get("/", &cookie)
        .await
        .is(200)
        .says("Signed in as <b>Mara</b>");
    lab.get("/api/v1/ops", &cookie).await.is(200);
    let row = sqlx::query("SELECT role,kind,verified_email FROM actors")
        .fetch_all(&lab.pool)
        .await
        .unwrap();
    assert_eq!(row.len(), 1);
    assert_eq!(row[0].get::<&str, _>("role"), "owner");
    assert_eq!(row[0].get::<&str, _>("verified_email"), "mara@example.test");
    // The route is gone for good, and a new start prints nothing.
    lab.get(&path, "").await.is(404).says(GONE);
    let none = people::start_link(&lab.runtime().await, ORIGIN, lab.ws).await;
    assert!(none.unwrap().is_none());
    lab.done().await;
}

#[tokio::test]
async fn two_first_owners_at_once_make_one() {
    let lab = Lab::new().await;
    for _ in 0..3 {
        let path = lab.start_link().await;
        let mut pages = vec![];
        for _ in 0..6 {
            pages.push(lab.get(&path, "").await.is(200));
        }
        let emails: Vec<String> = (0..6).map(|n| format!("p{n}@example.test")).collect();
        let fields: Vec<_> = emails
            .iter()
            .map(|e| [("name", "Mara"), ("email", e.as_str())])
            .collect();
        let tries = pages
            .iter()
            .zip(&fields)
            .map(|(page, fields)| lab.join_from(page, &path, fields));
        let mut tries: Vec<_> = tries.map(Box::pin).collect();
        // Polled together, so they meet at the lock.
        let (a, b, c, d, e, f) = {
            let mut next = || tries.pop().unwrap();
            tokio::join!(next(), next(), next(), next(), next(), next())
        };
        let all = [a, b, c, d, e, f].map(|r| r.status.as_u16());
        assert_eq!(all.iter().filter(|s| **s == 303).count(), 1, "{all:?}");
        assert_eq!(all.iter().filter(|s| **s == 404).count(), 5, "{all:?}");
        assert_eq!(lab.count("SELECT count(*) FROM actors").await, 1);
        assert_eq!(lab.count("SELECT count(*) FROM connections").await, 1);
        lab.exec("TRUNCATE actors,connections,invites,token_families,audit_events CASCADE")
            .await;
    }
    lab.done().await;
}

#[tokio::test]
async fn a_start_link_ends_after_an_hour_and_with_the_next_start() {
    let lab = Lab::new().await;
    let old = lab.start_link().await;
    let page = lab.get(&old, "").await.is(200);
    let path = lab.start_link().await;
    assert_ne!(old, path);
    lab.get(&old, "").await.is(404).says(GONE);
    // A form opened before does not help either.
    lab.join_from(&page, &old, &ME).await.is(404).says(GONE);

    let page = lab.get(&path, "").await.is(200);
    let hour: bool = sqlx::query_scalar(
        "SELECT expires_at BETWEEN now()+interval '59 minutes' AND now()+interval '1 hour' FROM invites",
    )
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    assert!(hour);
    lab.exec("UPDATE invites SET expires_at=now()-interval '1 second'")
        .await;
    lab.get(&path, "").await.is(404).says(GONE);
    lab.join_from(&page, &path, &ME).await.is(404).says(GONE);
    assert_eq!(lab.count("SELECT count(*) FROM actors").await, 0);
    lab.done().await;
}

#[tokio::test]
async fn guessing_and_scanning_use_nothing_up() {
    let lab = Lab::new().await;
    let path = lab.start_link().await;
    // A mail scanner or a chat preview opens every link it sees, some more than once.
    for method in ["GET", "GET", "HEAD", "OPTIONS", "PUT", "DELETE"] {
        let request = Request::builder().method(method).uri(&path);
        lab.send(request.body(Body::empty()).unwrap()).await;
    }
    // Some follow the form without our cookie, token or fields.
    lab.submit(&path, "", &[("action", "join"), ME[0], ME[1]])
        .await
        .is(403);
    assert_eq!(lab.count("SELECT count(*) FROM actors").await, 0);
    let digest: Vec<u8> = sqlx::query_scalar("SELECT lookup_digest FROM invites")
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    let id: Id = sqlx::query_scalar("SELECT id FROM invites")
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    // What the database holds opens nothing, and neither do near misses.
    for guess in [
        keys::b64(&digest),
        hex::encode(&digest),
        id.to_string(),
        keys::b64(&keys::random::<32>()),
        "x".into(),
        "%00".into(),
        "a".repeat(5000),
        path.trim_start_matches("/start/")[..42].to_owned(),
        path.trim_start_matches("/start/").to_uppercase(),
    ] {
        for route in ["start", "join"] {
            let page = lab.get(&format!("/{route}/{guess}"), "").await;
            assert_eq!(page.status, 404, "{route} {guess}");
        }
    }
    // Nobody can try for long.
    let mut last = 200;
    for _ in 0..200 {
        let guess = keys::b64(&keys::random::<32>());
        last = lab.get(&format!("/join/{guess}"), "").await.status.as_u16();
    }
    assert_eq!(last, 429);
    lab.done().await;
}

#[tokio::test]
async fn a_second_press_gets_the_same_owner_and_nobody_else_does() {
    let lab = Lab::new().await;
    let path = lab.start_link().await;
    let page = lab.get(&path, "").await.is(200);
    let other = lab.get(&path, "").await.is(200);
    // A browser drops the answer to the first of two presses, and its cookie with it.
    lab.join_from(&page, &path, &ME).await.is(303);
    let cookie = lab
        .join_from(&page, &path, &ME)
        .await
        .is(303)
        .cookie("zack_session");
    lab.get("/api/v1/ops", &cookie).await.is(200);
    lab.join_from(&other, &path, &ME).await.is(404).says(GONE);
    assert_eq!(lab.count("SELECT count(*) FROM actors").await, 1);
    // A minute later it is only a used link.
    lab.exec("UPDATE invites SET accepted_at=accepted_at-interval '2 minutes'")
        .await;
    lab.join_from(&page, &path, &ME).await.is(404).says(GONE);
    lab.done().await;
}

#[tokio::test]
async fn an_empty_server_says_where_its_link_is() {
    let lab = Lab::new().await;
    let front = lab.get("/", "").await.is(200).says("log");
    assert!(!front.body.contains("name=\"email\""));
    check_page("front, nobody yet", &front);
    // The command gets the way out, not a fault of the server.
    let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let key = Ed25519KeyPair::from_pkcs8(bytes.as_ref()).unwrap();
    let refused = lab.ask_device(&key).await.is(400).json();
    assert_eq!(refused["error"], "sign_in_first");
    assert_eq!(
        refused["error_description"],
        format!("Open {ORIGIN} and sign in first.")
    );
    lab.owner().await;
    lab.ask_device(&key).await.is(200);
    lab.done().await;
}

/// Two quick presses on "Send code" made two workspaces.
#[tokio::test]
async fn two_first_requests_make_one_workspace() {
    let (admin, database, pool) = database().await;
    let options = admin
        .parse::<PgConnectOptions>()
        .unwrap()
        .database(&database);
    for role in [None, Some("zack_runtime")] {
        let options = match role {
            Some(role) => options.clone().options([("role", role)]),
            None => options.clone(),
        };
        let shared = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(options)
            .await
            .unwrap();
        let mut core = Core::new(shared.clone(), Some(VaultRoot::new(1, [42; 32])));
        core.public_origin = ORIGIN.into();
        core.dev_mode = true;
        let router = build_router_with(Arc::new(core), ServerConfig::default());
        let press = || async {
            let request = Request::post("/api/auth/email")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "email": "mara@example.test" }).to_string(),
                ));
            router.clone().oneshot(request.unwrap()).await.unwrap()
        };
        let all = tokio::join!(press(), press(), press(), press());
        for reply in [all.0, all.1, all.2, all.3] {
            assert_eq!(reply.status(), 200);
        }
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 1);
        shared.close().await;
        sqlx::query("TRUNCATE workspaces CASCADE")
            .execute(&pool)
            .await
            .unwrap();
    }
    pool.close().await;
    let root = PgPool::connect(&admin).await.unwrap();
    sqlx::query(&format!("DROP DATABASE {database} WITH (FORCE)"))
        .execute(&root)
        .await
        .unwrap();
}

#[tokio::test]
async fn the_server_knows_its_only_workspace() {
    let (admin, name, pool) = database().await;
    let runtime = admin
        .parse::<PgConnectOptions>()
        .unwrap()
        .database(&name)
        .options([("role", "zack_runtime")]);
    let runtime = PgPool::connect_with(runtime).await.unwrap();
    let made = people::home(&pool).await.unwrap().unwrap();
    assert_eq!(people::home(&pool).await.unwrap(), Some(made));
    assert_eq!(people::home(&runtime).await.unwrap(), Some(made));
    // An import fills another one while the first is still empty: that one is meant.
    let person = "INSERT INTO actors(workspace_id,name,handle,kind) VALUES($1,'a','a','human')";
    let add = |slug: &'static str| {
        let pool = pool.clone();
        async move {
            let id: Id = sqlx::query_scalar("INSERT INTO workspaces(slug) VALUES($1) RETURNING id")
                .bind(slug)
                .fetch_one(&pool)
                .await
                .unwrap();
            sqlx::query(person).bind(id).execute(&pool).await.unwrap();
            id
        }
    };
    let imported = add("imported").await;
    assert_eq!(people::home(&pool).await.unwrap(), Some(imported));
    assert_eq!(people::home(&runtime).await.unwrap(), Some(imported));
    // With two in use nobody can tell, so the server does not pick one.
    add("second").await;
    assert_eq!(people::home(&pool).await.unwrap(), None);
    assert_eq!(people::home(&runtime).await.unwrap(), None);
    // It has people, so it does not send anybody to its log.
    let mut core = Core::new(runtime.clone(), Some(VaultRoot::new(1, [42; 32])));
    core.public_origin = ORIGIN.into();
    let front = build_router_with(Arc::new(core), ServerConfig::default())
        .oneshot(Request::get("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let front = to_bytes(front.into_body(), usize::MAX).await.unwrap();
    assert!(!String::from_utf8_lossy(&front).contains("Nobody is here yet"));
    pool.close().await;
    let root = PgPool::connect(&admin).await.unwrap();
    sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .execute(&root)
        .await
        .unwrap();
}

// Colleagues

#[tokio::test]
async fn a_colleague_joins_with_one_link() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    check_page("people", &lab.get("/people", &owner).await.is(200));
    let fields = [
        ("action", "invite"),
        ("name", "Noor <b>"),
        ("role", "member"),
        ("email", ""),
    ];
    let shown = lab.act("/people", &owner, &fields).await.is(200);
    check_page("people, link", &shown);
    let path = shown.link();
    // Work can wait for them before they have ever been here.
    let noor = lab.person("Noor <b>").await;
    let issue = json!({ "id": Id::new_v4(), "mode": "commit",
        "fields": { "title": "Call the bakery", "assignee": noor } });
    lab.own_op(&owner, "issue.create", issue).await.is(200);

    let page = lab.get(&path, "").await.is(200).says("Noor &lt;b&gt;");
    check_page("join", &page);
    let done = lab
        .join_from(&page, &path, &[("email", "noor@example.test")])
        .await
        .is(303);
    // Everybody gets the same page with the one command to install.
    assert_eq!(done.header("location"), "/download");
    let cookie = done.cookie("zack_session");
    lab.get("/", &cookie).await.is(200).says("Call the bakery");
    lab.get(&path, "").await.is(404).says(GONE);
    let row = sqlx::query("SELECT role,verified_email FROM actors WHERE id=$1")
        .bind(noor)
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    assert_eq!(row.get::<&str, _>("role"), "member");
    assert_eq!(row.get::<&str, _>("verified_email"), "noor@example.test");
    // A member sees who is here and can change nothing.
    let people = lab.get("/people", &cookie).await.is(200).says("Mara");
    assert!(!people.body.contains("name=\"action\" value=\"invite\""));
    lab.done().await;
}

#[tokio::test]
async fn one_form_is_one_invitation() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let page = lab.get("/people", &owner).await.is(200);
    let (csrf, number) = (page.hidden("csrf"), page.hidden("challenge"));
    let fields = [
        ("csrf", csrf.as_str()),
        ("challenge", number.as_str()),
        ("action", "invite"),
        ("name", "Noor"),
        ("role", "member"),
    ];
    let first = lab.submit("/people", &owner, &fields).await.is(200).link();
    let second = lab.submit("/people", &owner, &fields).await.is(200).link();
    assert_eq!(first, second);
    let humans = "SELECT count(*) FROM actors WHERE kind='human'";
    assert_eq!(lab.count(humans).await, 2);
    lab.join(&first, &[("email", "noor@example.test")])
        .await
        .is(303);
    lab.submit("/people", &owner, &fields).await.is(409);
    // Another colleague of the same name is another person.
    let other = lab.invite(&owner, "Noor", "member", "").await;
    assert_ne!(first, other);
    assert_eq!(lab.count(humans).await, 3);
    lab.done().await;
}

#[tokio::test]
async fn used_expired_and_revoked_links_answer_alike() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let email = [("email", "x@example.test")];
    let unknown = lab
        .get(&format!("/join/{}", keys::b64(&keys::random::<32>())), "")
        .await
        .is(404)
        .body;

    let used = lab.invite(&owner, "Used", "member", "").await;
    let page = lab.get(&used, "").await.is(200);
    lab.join(&used, &[("email", "used@example.test")])
        .await
        .is(303);
    assert_eq!(
        lab.join_from(&page, &used, &email).await.is(404).body,
        unknown
    );

    let expired = lab.invite(&owner, "Late", "member", "").await;
    let page = lab.get(&expired, "").await.is(200);
    let week: bool = sqlx::query_scalar(
        "SELECT expires_at BETWEEN now()+interval '167 hours' AND now()+interval '7 days'
         FROM invites WHERE accepted_at IS NULL",
    )
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    assert!(week);
    lab.exec("UPDATE invites SET expires_at=now()-interval '1 second' WHERE accepted_at IS NULL")
        .await;
    assert_eq!(
        lab.join_from(&page, &expired, &email).await.is(404).body,
        unknown
    );
    assert_eq!(lab.get(&expired, "").await.is(404).body, unknown);

    // A new link for the same person ends the one before.
    let late = lab.person("Late").await;
    let own = format!("/people/{late}");
    let first = lab.act(&own, &owner, &[("action", "link")]).await.link();
    let page = lab.get(&first, "").await.is(200);
    let second = lab.act(&own, &owner, &[("action", "link")]).await.link();
    assert_eq!(
        lab.join_from(&page, &first, &email).await.is(404).body,
        unknown
    );
    // Taking the person off the list ends the link too.
    let page = lab.get(&second, "").await.is(200);
    lab.act(&own, &owner, &[("action", "remove_now")])
        .await
        .is(303);
    assert_eq!(
        lab.join_from(&page, &second, &email).await.is(404).body,
        unknown
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM actors WHERE verified_email='x@example.test'")
            .await,
        0
    );
    lab.done().await;
}

#[tokio::test]
async fn one_link_lets_one_person_in() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let path = lab.invite(&owner, "Noor", "admin", "").await;
    let (a, b) = (lab.get(&path, "").await, lab.get(&path, "").await);
    let (a, b) = tokio::join!(
        lab.join_from(&a, &path, &[("email", "a@example.test")]),
        lab.join_from(&b, &path, &[("email", "b@example.test")])
    );
    let mut both = [a.status.as_u16(), b.status.as_u16()];
    both.sort();
    assert_eq!(both, [303, 404]);
    assert_eq!(
        lab.count("SELECT count(*) FROM connections WHERE client_id='zack-web'")
            .await,
        2
    );
    lab.done().await;
}

#[tokio::test]
async fn a_link_never_opens_somebody_elses_account() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let path = lab.invite(&owner, "Noor", "member", "").await;
    // The address of the owner is no way in, however it is spelled.
    for email in ["mara@example.test", " MARA@example.TEST "] {
        let refused = lab.join(&path, &[("email", email)]).await.is(409);
        assert!(!refused.header("set-cookie").contains("zack_session"));
    }
    // A link made for one address takes no other.
    let bound = lab
        .invite(&owner, "Finn", "member", "Finn@example.test")
        .await;
    lab.join(&bound, &[("email", "thief@example.test")])
        .await
        .is(303);
    let finn = lab.person("Finn").await;
    let email: String = sqlx::query_scalar("SELECT verified_email FROM actors WHERE id=$1")
        .bind(finn)
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    assert_eq!(email, "finn@example.test", "the form cannot change it");
    // Nobody is invited twice.
    for taken in ["finn@example.test", "MARA@example.test"] {
        let fields = [
            ("action", "invite"),
            ("name", "Again"),
            ("role", "owner"),
            ("email", taken),
        ];
        lab.act("/people", &owner, &fields).await.is(409);
    }
    // Before they join, nobody can sign in as an invited person.
    assert_eq!(
        lab.count("SELECT count(*) FROM actors WHERE name='Noor' AND verified_email IS NULL")
            .await,
        1
    );
    lab.done().await;
}

fn mail() -> ServerConfig {
    ServerConfig {
        resend_api_key: Some("not-a-key".into()),
        mail_from: Some("zack@example.test".into()),
        // Nothing listens there, and nothing leaves this machine.
        mail_api: Some("http://127.0.0.1:9".into()),
        ..ServerConfig::default()
    }
}
/// With mail set up, holding the link is not enough: the address has to be theirs.
#[tokio::test]
async fn with_mail_a_forwarded_link_needs_the_address() {
    let lab = Lab::with(mail(), false).await;
    // The first owner needs no mail even then, however often they press.
    let start = lab.start_link().await;
    let page = lab.get(&start, "").await.is(200);
    lab.join_from(&page, &start, &ME).await.is(303);
    let owner = lab
        .join_from(&page, &start, &ME)
        .await
        .is(303)
        .cookie("zack_session");
    let path = lab
        .invite(&owner, "Noor", "member", "noor@example.test")
        .await;
    let page = lab.get(&path, "").await.is(200);
    let code = lab
        .join_from(&page, &path, &[("email", "thief@example.test")])
        .await
        .is(200)
        .says("Six-digit code")
        .says("noor@example.test");
    assert!(!code.body.contains("thief"));
    let challenge = code.hidden("challenge");
    let csrf = code.hidden("csrf");
    let cookie = page.cookie("zack_pre");
    let answer = |code: String| {
        let (lab, path, cookie, challenge, csrf) = (&lab, &path, &cookie, &challenge, &csrf);
        async move {
            let fields = [
                ("csrf", csrf.as_str()),
                ("action", "verify"),
                ("challenge", challenge.as_str()),
                ("otp", code.as_str()),
            ];
            lab.submit(path, cookie, &fields).await
        }
    };
    answer("00000x".into()).await.is(401);
    let digest: Vec<u8> = sqlx::query_scalar("SELECT verifier_digest FROM auth_challenges")
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    let id: Id = challenge.parse().unwrap();
    let right = mailed_code(id, &digest);
    // It is a code for this link, not a sign-in of its own.
    let body = json!({ "challenge_id": id, "code": right });
    let other = Request::post("/api/auth/verify").header(header::CONTENT_TYPE, "application/json");
    lab.send(other.body(Body::from(body.to_string())).unwrap())
        .await
        .is(401);
    lab.exec("UPDATE auth_challenges SET state='pending',consumed_at=NULL,attempts=0")
        .await;
    // Nor for another link.
    let elsewhere = lab.invite(&owner, "Finn", "owner", "").await;
    let page = lab.get(&elsewhere, "").await;
    let fields = [
        ("csrf", page.hidden("csrf")),
        ("action", "verify".into()),
        ("challenge", challenge.clone()),
        ("otp", right.clone()),
    ];
    let fields: Vec<_> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
    lab.submit(&elsewhere, &page.cookie("zack_pre"), &fields)
        .await
        .is(401);
    answer(right).await.is(303).cookie("zack_session");
    // Five wrong tries end a code.
    let page = lab.get(&elsewhere, "").await;
    let sent = lab
        .join_from(&page, &elsewhere, &[("email", "finn@example.test")])
        .await
        .is(200);
    for _ in 0..7 {
        let fields = [
            ("csrf", sent.hidden("csrf")),
            ("action", "verify".into()),
            ("challenge", sent.hidden("challenge")),
            ("otp", "nope".into()),
        ];
        let fields: Vec<_> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        lab.submit(&elsewhere, &page.cookie("zack_pre"), &fields)
            .await
            .is(401);
    }
    assert_eq!(
        lab.count("SELECT max(attempts)::bigint FROM auth_challenges")
            .await,
        5
    );
    lab.done().await;
}

// Roles and removal

#[tokio::test]
async fn only_an_owner_changes_who_is_here() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let (mara, (noor, member), (finn, admin)) = (
        lab.person("Mara").await,
        lab.colleague(&owner, "Noor", "member").await,
        lab.colleague(&owner, "Finn", "admin").await,
    );
    let owners_form = lab.get("/people", &owner).await.hidden("csrf");
    let before = lab.roster().await;
    for cookie in [&member, &admin] {
        for target in [mara, noor, finn] {
            let path = format!("/people/{target}");
            lab.get(&path, cookie).await.is(403);
            // Their own valid token, and the one of the owner.
            let own = lab.get("/", cookie).await.hidden("csrf");
            for csrf in [&own, &owners_form] {
                for action in ["role", "remove", "remove_now", "link"] {
                    let fields = [
                        ("csrf", csrf.as_str()),
                        ("action", action),
                        ("role", "owner"),
                    ];
                    lab.submit(&path, cookie, &fields).await.is(403);
                }
            }
        }
        for csrf in [&owners_form, &lab.get("/", cookie).await.hidden("csrf")] {
            let fields = [
                ("csrf", csrf.as_str()),
                ("action", "invite"),
                ("name", "Evil"),
                ("role", "owner"),
            ];
            lab.submit("/people", cookie, &fields).await.is(403);
        }
    }
    assert_eq!(lab.roster().await, before);
    lab.done().await;
}

#[tokio::test]
async fn an_agent_never_changes_who_is_here() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let agent = lab.agent(&owner).await;
    // Even the token of the person's own app, and a v1 token of the owner, are not a browser.
    let old = format!("zk_{}", hex::encode(keys::random::<24>()));
    sqlx::query("INSERT INTO api_tokens(workspace_id,actor_id,name,prefix,token_hash) VALUES($1,$2,'old',$3,$4)")
        .bind(lab.ws)
        .bind(lab.person("Mara").await)
        .bind(&old[..15])
        .bind(hex::encode(keys::sha256(old.as_bytes())))
        .execute(&lab.pool)
        .await
        .unwrap();
    let mara = format!("/people/{}", lab.person("Mara").await);
    let join = lab.invite(&owner, "Noor", "member", "").await;
    let noor = format!("/people/{}", lab.person("Noor").await);
    let csrf = lab.get("/people", &owner).await.hidden("csrf");
    let before = lab.roster().await;
    for token in [agent.token(), &old] {
        for path in ["/people", &mara, &noor, &join, "/start/x"] {
            for cookie in ["", owner.as_str()] {
                let bearer = format!("Bearer {token}");
                let request = Request::get(path)
                    .header(header::AUTHORIZATION, &bearer)
                    .header(header::COOKIE, cookie);
                let page = lab.send(request.body(Body::empty()).unwrap()).await;
                // The list of people is for people.
                assert!(!page.body.contains("mara@example.test"), "{path}");
                for action in ["invite", "role", "link", "remove", "remove_now"] {
                    let fields = [
                        ("csrf", csrf.as_str()),
                        ("action", action),
                        ("name", "Evil"),
                        ("role", "owner"),
                        ("email", "evil@example.test"),
                    ];
                    let request = Request::post(path)
                        .header(header::AUTHORIZATION, &bearer)
                        .header(header::COOKIE, cookie)
                        .header(header::CONTENT_TYPE, FORM);
                    let reply = lab
                        .send(request.body(Body::from(form(&fields))).unwrap())
                        .await;
                    assert!(reply.status.as_u16() >= 400, "{path} {action}");
                }
            }
        }
    }
    assert_eq!(lab.roster().await, before);
    // No operation does it either, and none is called like it could.
    let ops = lab.get("/api/v1/ops", &owner).await.is(200).body;
    for word in ["person.", "people", "invite", "actor.", "role"] {
        assert!(!ops.contains(&format!("\"name\":\"{word}")), "{word}");
    }
    for op in ["person.invite", "person.role", "person.remove"] {
        lab.op(&agent, op, json!({}))
            .await
            .is(400)
            .says("is not an operation");
    }
    lab.done().await;
}

#[tokio::test]
async fn forged_forms_change_nothing() {
    let lab = Lab::new().await;
    let start = lab.start_link().await;
    let page = lab.get(&start, "").await.is(200);
    let (pre, csrf) = (page.cookie("zack_pre"), page.hidden("csrf"));
    let fields = [("csrf", csrf.as_str()), ("action", "join"), ME[0], ME[1]];
    let evil = ["https://evil.example", "http://127.0.0.1:3000.evil.example"];
    for origin in evil {
        lab.submit_from(&start, &pre, &fields, origin, "cross-site")
            .await
            .is(403);
    }
    lab.submit_from(&start, &pre, &fields, "null", "cross-site")
        .await
        .is(403);
    // The token belongs to this browser and to this link.
    lab.submit(&start, "zack_pre=AAAAAAAAAAAAAAAAAAAAAA", &fields)
        .await
        .is(403);
    assert_eq!(lab.count("SELECT count(*) FROM actors").await, 0);

    let owner = lab.owner().await;
    let (noor, noors) = lab.colleague(&owner, "Noor", "member").await;
    let own = format!("/people/{noor}");
    let list = lab.get("/people", &owner).await.hidden("csrf");
    let person = lab.get(&own, &owner).await.hidden("csrf");
    let foreign = lab.get("/people", &noors).await.is(200);
    assert!(!foreign.body.contains("name=\"csrf\""));
    let before = lab.roster().await;
    for (path, csrf) in [("/people", &list), (own.as_str(), &person)] {
        for action in ["invite", "role", "link", "remove", "remove_now"] {
            let fields = |csrf| {
                [
                    ("csrf", csrf),
                    ("action", action),
                    ("name", "Evil"),
                    ("role", "owner"),
                ]
            };
            for origin in evil {
                lab.submit_from(path, &owner, &fields(csrf), origin, "cross-site")
                    .await
                    .is(403);
            }
            lab.submit(path, &owner, &fields("AAAA")).await.is(403);
            lab.submit(path, &owner, &fields("")).await.is(403);
            // A token of another page is not one for this.
            let other = if path == "/people" { &person } else { &list };
            lab.submit(path, &owner, &fields(other)).await.is(403);
        }
    }
    assert_eq!(lab.roster().await, before);
    lab.done().await;
}

#[tokio::test]
async fn the_last_owner_stays() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let mara = format!("/people/{}", lab.person("Mara").await);
    lab.invite(&owner, "Never came", "owner", "").await;
    lab.get(&mara, &owner).await.is(200).says("The only owner");
    let path = lab.invite(&owner, "Noor", "owner", "").await;
    let noors = lab
        .join(&path, &[("email", "noor@example.test")])
        .await
        .is(303)
        .cookie("zack_session");
    let noor = format!("/people/{}", lab.person("Noor").await);
    // A form from when there were two of them. An invited owner who never came does not count.
    let old = lab.get(&mara, &owner).await.is(200).hidden("csrf");
    lab.act(&noor, &owner, &[("action", "role"), ("role", "member")])
        .await
        .is(303);
    let before = lab.roster().await;
    for fields in [
        &[("csrf", old.as_str()), ("action", "remove_now")][..],
        &[
            ("csrf", old.as_str()),
            ("action", "role"),
            ("role", "member"),
        ],
    ] {
        lab.submit(&mara, &owner, fields).await.is(409);
    }
    assert_eq!(lab.roster().await, before);
    lab.act(&noor, &owner, &[("action", "role"), ("role", "owner")])
        .await
        .is(303);
    // Two owners who remove each other at the same moment: one of them stays.
    let (a, b) = (
        lab.get(&noor, &owner).await.hidden("csrf"),
        lab.get(&mara, &noors).await.hidden("csrf"),
    );
    let (a, b) = ([("csrf", a.as_str())], [("csrf", b.as_str())]);
    let (a, b) = (
        [a[0], ("action", "remove_now")],
        [b[0], ("action", "remove_now")],
    );
    let (a, b) = tokio::join!(lab.submit(&noor, &owner, &a), lab.submit(&mara, &noors, &b));
    let mut both = [a.status.as_u16(), b.status.as_u16()];
    both.sort();
    assert_eq!(both, [303, 403]);
    assert_eq!(
        lab.count("SELECT count(*) FROM actors WHERE role='owner' AND enabled AND verified_email IS NOT NULL")
            .await,
        1
    );
    lab.done().await;
}

#[tokio::test]
async fn a_role_changes_at_once() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let (noor, noors) = lab.colleague(&owner, "Noor", "member").await;
    let own = format!("/people/{noor}");
    lab.get(&own, &noors).await.is(403);
    lab.act(&own, &owner, &[("action", "role"), ("role", "owner")])
        .await
        .is(303);
    lab.get(&own, &noors).await.is(200);
    // What she hands out as an owner ends when she no longer is one.
    let path = lab.invite(&noors, "Friend", "owner", "").await;
    let page = lab.get(&path, "").await.is(200);
    // Forms she opened as an owner, with tokens that stay valid for her session.
    let list = lab.get("/people", &noors).await.hidden("csrf");
    let single = lab.get(&own, &noors).await.hidden("csrf");
    lab.act(&own, &owner, &[("action", "role"), ("role", "member")])
        .await
        .is(303);
    let before = lab.roster().await;
    for (path, csrf) in [("/people", &list), (own.as_str(), &single)] {
        let actions: &[&str] = match path {
            "/people" => &["invite"],
            _ => &["role", "link", "remove", "remove_now"],
        };
        for action in actions {
            let fields = [
                ("csrf", csrf.as_str()),
                ("action", *action),
                ("name", "Evil"),
                ("role", "owner"),
            ];
            lab.submit(path, &noors, &fields).await.is(403);
        }
    }
    assert_eq!(lab.roster().await, before);
    lab.join_from(&page, &path, &[("email", "friend@example.test")])
        .await
        .is(404)
        .says(GONE);
    for role in ["", "root", "Owner"] {
        lab.act(&own, &owner, &[("action", "role"), ("role", role)])
            .await
            .is(400);
    }
    // A name that reads as another one.
    for name in ["No\u{200B}or", "\u{202E}rooN", "Noor\nMara"] {
        let fields = [("action", "invite"), ("name", name), ("role", "member")];
        lab.act("/people", &owner, &fields).await.is(400);
    }
    let roles: Value = sqlx::query_scalar(
        "SELECT jsonb_agg(safe_changes->0->>'after' ORDER BY sync_seq) FROM audit_events WHERE op='person.role'",
    )
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    assert_eq!(roles, json!(["owner", "member"]));
    lab.done().await;
}

/// One press agrees to the computer the browser is on. The program there comes for its answer a
/// moment later, and in between that person can be removed and let in again.
#[tokio::test]
async fn a_press_from_before_a_removal_connects_nothing() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let (noor, session) = lab.colleague(&owner, "Noor", "member").await;
    let state = "s".repeat(43);
    let mut tries = vec![];
    for _ in 0..2 {
        let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(bytes.as_ref()).unwrap();
        let challenge = keys::b64(&keys::sha256(VERIFIER.as_bytes()));
        let public = keys::b64(key.public_key().as_ref());
        let fields = [
            ("client_id", "zack-cli"),
            ("label", "laptop"),
            ("proof_public_key", public.as_str()),
            ("code_challenge", &challenge),
            ("redirect_uri", "http://127.0.0.1:41000/zack"),
            ("state", &state),
        ];
        let request = Request::post("/oauth/device/code").header(header::CONTENT_TYPE, FORM);
        let request = request.body(Body::from(form(&fields))).unwrap();
        let asked = lab.send(request).await.is(200).json();
        let page = lab
            .act(&card_of(&asked), &session, &[("action", "approve")])
            .await
            .is(200);
        let code = page.body.split("?code=").nth(1).expect("a way back");
        let code = code.split('&').next().unwrap().to_owned();
        tries.push((key, asked, code));
    }
    let redeem = async |(key, asked, code): &(Ed25519KeyPair, Value, String)| {
        let body = form(&[
            ("grant_type", DEVICE),
            ("client_id", "zack-cli"),
            ("device_code", asked["device_code"].as_str().unwrap()),
            ("code_verifier", VERIFIER),
            ("code", code),
        ]);
        lab.proven(key, "/oauth/token", FORM, body, "", "").await
    };
    // It works while nothing happens to her.
    redeem(&tries[0]).await.is(200);
    lab.remove(noor, &owner).await;
    let back = lab.relink(noor, &owner, &[]).await;
    lab.join(&back, &[]).await.is(303);
    redeem(&tries[1]).await.is(400);
    lab.done().await;
}

#[tokio::test]
async fn a_removed_person_is_out_at_once_and_their_work_stays() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let (noor, session) = lab.colleague(&owner, "Noor", "owner").await;
    let agent = lab.agent(&session).await;
    let issue =
        json!({ "id": Id::new_v4(), "mode": "commit", "fields": { "title": "Written by Noor" } });
    lab.own_op(&session, "issue.create", issue).await.is(200);
    // A device she approved but that has not fetched its token yet.
    let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let key = Ed25519KeyPair::from_pkcs8(bytes.as_ref()).unwrap();
    let waiting = lab.ask_device(&key).await.is(200).json();
    let path = card_of(&waiting);
    let typed = waiting["user_code"].as_str().unwrap();
    lab.act(&path, &session, &[("action", "approve"), ("code", typed)])
        .await
        .is(303);
    // A way back in that she prepared, and a form she still has open.
    let back = lab.invite(&session, "Noor again", "owner", "").await;
    let back_page = lab.get(&back, "").await.is(200);
    let form_open = lab.get("/people", &session).await.hidden("csrf");
    let mut stream = {
        let request = Request::get("/api/v1/stream")
            .header(header::COOKIE, &session)
            .extension(axum::extract::ConnectInfo::<std::net::SocketAddr>(
                "127.0.0.1:1".parse().unwrap(),
            ));
        let reply = lab
            .router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(reply.status(), 200);
        reply.into_body()
    };
    // Keys: one collection the team uses, one that nobody else ever saw.
    let mara = lab.person("Mara").await;
    for (slug, others) in [("team", vec![mara]), ("own", vec![])] {
        sqlx::query("INSERT INTO key_collections(workspace_id,slug,owner_id,purpose,visible_to,approvers) VALUES($1,$2,$3,'x',$4,$5)")
            .bind(lab.ws)
            .bind(slug)
            .bind(noor)
            .bind(&others)
            .bind([others.clone(), vec![noor]].concat())
            .execute(&lab.pool)
            .await
            .unwrap();
    }

    lab.exec("UPDATE actors SET slack_user_id='U1' WHERE name='Noor'")
        .await;
    let epoch = "SELECT access_epoch FROM workspaces";
    let before = lab.count(epoch).await;
    let own = format!("/people/{noor}");
    let ask = lab
        .act(&own, &owner, &[("action", "remove")])
        .await
        .is(200)
        .says("Remove Noor?");
    check_page("remove", &ask);
    lab.get("/api/v1/ops", &session).await.is(200);
    lab.act(&own, &owner, &[("action", "remove_now")])
        .await
        .is(303);

    // Browser, agent, refresh, the open stream, the approved device and the prepared link.
    lab.get("/api/v1/ops", &session).await.is(401);
    let fields = [
        ("csrf", form_open.as_str()),
        ("action", "invite"),
        ("name", "Evil"),
        ("role", "owner"),
    ];
    let late = lab.submit("/people", &session, &fields).await;
    assert!(late.status.as_u16() >= 400);
    lab.op(&agent, "directory", json!({})).await.is(401);
    let refresh = agent.tokens["refresh_token"].as_str().unwrap();
    let body = form(&[("grant_type", "refresh_token"), ("refresh_token", refresh)]);
    lab.proven(&agent.key, "/oauth/token", FORM, body, refresh, "")
        .await
        .is(400);
    let ended = tokio::time::timeout(Duration::from_secs(5), async {
        use axum::body::HttpBody;
        while std::future::poll_fn(|cx| std::pin::Pin::new(&mut stream).poll_frame(cx))
            .await
            .is_some()
        {}
    });
    ended.await.expect("the open stream ends by itself");
    let body = form(&[
        ("grant_type", DEVICE),
        ("client_id", "zack-cli"),
        ("device_code", waiting["device_code"].as_str().unwrap()),
        ("code_verifier", VERIFIER),
    ]);
    lab.proven(&key, "/oauth/token", FORM, body, "", "")
        .await
        .is(400);
    lab.join_from(&back_page, &back, &[("email", "noor2@example.test")])
        .await
        .is(404);
    let live = "SELECT count(*) FROM connections c JOIN actors a ON a.id=c.actor_id
        WHERE c.revoked_at IS NULL AND (a.name='Noor' OR a.owner_id=(SELECT id FROM actors WHERE name='Noor'))";
    assert_eq!(lab.count(live).await, 0);
    assert_eq!(
        lab.count("SELECT count(*) FROM actors a JOIN actors o ON o.id=a.owner_id WHERE o.name='Noor' AND a.enabled").await,
        0
    );

    // The work stays, and so do the keys the team used. The private ones stay closed.
    let kept = "SELECT count(*) FROM issues WHERE title='Written by Noor' AND archived_at IS NULL";
    assert_eq!(lab.count(kept).await, 1);
    let owner_of = |slug: &'static str| {
        let pool = lab.pool.clone();
        async move {
            sqlx::query_as::<_, (Id, bool)>(
                "SELECT owner_id,$2=ANY(visible_to||writers||approvers) FROM key_collections WHERE slug=$1",
            )
            .bind(slug)
            .bind(noor)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(owner_of("team").await, (mara, false));
    assert_eq!(owner_of("own").await.0, noor);
    assert!(lab.count(epoch).await > before, "every replica loads again");

    // Invited again, she is the same person as before, as a plain member and only by the new link.
    let path = lab
        .act(&own, &owner, &[("action", "link")])
        .await
        .is(200)
        .link();
    // Not back yet, so an old Slack button does not answer for her.
    let ready = "SELECT count(*) FROM actors WHERE name='Noor' AND (slack_user_id IS NOT NULL OR verified_email IS NOT NULL)";
    assert_eq!(lab.count(ready).await, 0);
    lab.get("/api/v1/ops", &session).await.is(401);
    lab.op(&agent, "directory", json!({})).await.is(401);
    let again = lab
        .join(&path, &[("email", "other@example.test")])
        .await
        .is(303)
        .cookie("zack_session");
    lab.get("/api/v1/ops", &again).await.is(200);
    lab.op(&agent, "directory", json!({})).await.is(401);
    let row: (String, String) =
        sqlx::query_as("SELECT role,verified_email FROM actors WHERE id=$1")
            .bind(noor)
            .fetch_one(&lab.pool)
            .await
            .unwrap();
    assert_eq!(row, ("member".into(), "noor@example.test".into()));
    lab.done().await;
}

/// Without mail, or with a dead address, no code reaches anybody. The machine of the server helps.
#[tokio::test]
async fn whoever_runs_the_server_lets_a_locked_out_person_back_in() {
    let lab = Lab::new().await;
    let pool = lab.runtime().await;
    let link = async |who: Option<&str>| {
        let link = people::sign_in_link(&pool, ORIGIN, lab.ws, who).await;
        link.map(|link| link.strip_prefix(ORIGIN).unwrap().to_owned())
    };
    assert!(link(None).await.unwrap_err().contains("nobody is here yet"));
    let owner = lab.owner().await;
    let (noor, _) = lab.colleague(&owner, "Noor", "member").await;
    lab.exec("UPDATE token_families SET expires_at=now()-interval '1 second'")
        .await;
    // The page where they get stuck names the way out.
    let front = lab.get("/", &owner).await.is(200);
    let fields = [
        ("csrf", front.hidden("csrf")),
        ("action", "email".into()),
        ("email", "mara@example.test".into()),
    ];
    let fields: Vec<_> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let stuck = lab.submit("/", &front.cookie("zack_pre"), &fields).await;
    check_page("locked out", &stuck);
    stuck.is(503).says("zack-server --sign-in-link");

    // A newer link ends the one before, and an hour ends any.
    let old = link(None).await.unwrap();
    let path = link(None).await.unwrap();
    lab.get(&old, "").await.is(404).says(GONE);
    let hour: bool = sqlx::query_scalar(
        "SELECT expires_at<=now()+interval '1 hour' FROM invites WHERE accepted_at IS NULL AND revoked_at IS NULL",
    )
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    assert!(hour);
    let page = lab.get(&path, "").await.is(200).says("Sign in as Mara");
    check_page("sign in again", &page);
    assert_eq!(page.hidden_email(), "mara@example.test");
    // Not with the address of somebody else, but with a new one of their own.
    lab.join_from(&page, &path, &[("email", "noor@example.test")])
        .await
        .is(409);
    let back = lab
        .join_from(&page, &path, &[("email", "new@example.test")])
        .await
        .is(303);
    assert_eq!(back.header("location"), "/");
    let owner = back.cookie("zack_session");
    lab.get("/", &owner)
        .await
        .is(200)
        .says("Signed in as <b>Mara</b>");
    lab.get(&path, "").await.is(404).says(GONE);
    let row: (String, String) =
        sqlx::query_as("SELECT role,verified_email FROM actors WHERE name='Mara'")
            .fetch_one(&lab.pool)
            .await
            .unwrap();
    assert_eq!(row, ("owner".into(), "new@example.test".into()));
    let history = "SELECT count(*) FROM audit_events WHERE op=";
    let made = lab.count(&format!("{history}'person.sign_in_link'")).await;
    let used = lab.count(&format!("{history}'person.sign_in'")).await;
    assert_eq!((made, used), (2, 1));

    // Colleagues get stuck the same way. They stay who they are.
    let path = link(Some(" Noor@example.test ")).await.unwrap();
    let noors = lab
        .join(&path, &[("email", "noor@example.test")])
        .await
        .is(303)
        .cookie("zack_session");
    let own = format!("/people/{noor}");
    lab.get(&own, &noors).await.is(403);
    assert!(link(Some("stranger@example.test")).await.is_err());
    // With two owners somebody has to say which one. A role or a removal ends an open link.
    lab.act(&own, &owner, &[("action", "role"), ("role", "owner")])
        .await
        .is(303);
    let which = link(None).await.unwrap_err();
    assert!(which.contains("noor@example.test") && which.contains("new@example.test"));
    let path = link(Some("noor@example.test")).await.unwrap();
    lab.act(&own, &owner, &[("action", "role"), ("role", "member")])
        .await
        .is(303);
    lab.get(&path, "").await.is(404).says(GONE);
    let path = link(Some("noor@example.test")).await.unwrap();
    lab.act(&own, &owner, &[("action", "remove_now")])
        .await
        .is(303);
    lab.get(&path, "").await.is(404).says(GONE);
    assert!(link(Some("noor@example.test")).await.is_err());
    lab.done().await;
}

/// The code of a mailed challenge, found with the root key that only the tests hold.
fn mailed_code(challenge: Id, digest: &[u8]) -> String {
    let ring = keys::KeyRing::new(Some(&VaultRoot::new(1, [42; 32])));
    (0..1_000_000)
        .map(|n| format!("{n:06}"))
        .find(|code| ring.mac("otp", &[challenge.as_bytes(), code.as_bytes()]) == digest[..])
        .unwrap()
}
/// A sign-in that ends while its person is being removed would wait for a later invitation.
#[tokio::test]
async fn a_sign_in_during_the_removal_leaves_no_session() {
    let lab = Lab::with(mail(), false).await;
    lab.owner().await;
    let front = lab.get("/", "").await.is(200);
    let (csrf, pre) = (front.hidden("csrf"), front.cookie("zack_pre"));
    let fields = [
        ("csrf", csrf.as_str()),
        ("action", "email"),
        ("email", "mara@example.test"),
    ];
    let sent = lab
        .submit("/", &pre, &fields)
        .await
        .is(200)
        .says("zack-server --sign-in-link");
    check_page("code", &sent);
    let challenge = sent.hidden("challenge");
    let digest: Vec<u8> = sqlx::query_scalar("SELECT verifier_digest FROM auth_challenges")
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    let code = mailed_code(challenge.parse().unwrap(), &digest);
    let csrf = sent.hidden("csrf");
    let fields = [
        ("csrf", csrf.as_str()),
        ("action", "verify"),
        ("challenge", challenge.as_str()),
        ("otp", code.as_str()),
    ];
    let before = lab.count("SELECT count(*) FROM connections").await;
    // The removal holds the workspace. The sign-in has to wait and then see what it did.
    let mut removal = lab.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces FOR UPDATE")
        .execute(&mut *removal)
        .await
        .unwrap();
    let (late, ()) = tokio::join!(lab.submit("/", &pre, &fields), async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        sqlx::query("UPDATE actors SET enabled=false")
            .execute(&mut *removal)
            .await
            .unwrap();
        removal.commit().await.unwrap();
    });
    late.is(401);
    assert_eq!(lab.count("SELECT count(*) FROM connections").await, before);
    lab.done().await;
}

#[tokio::test]
async fn removed_addresses_come_back_only_by_name() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    lab.exec(
        "INSERT INTO removed_logins(workspace_id,email) SELECT id,'gone@example.test' FROM workspaces",
    )
    .await;
    let open = lab.invite(&owner, "Somebody", "member", "").await;
    lab.join(&open, &[("email", "gone@example.test")])
        .await
        .is(409);
    let named = lab
        .invite(&owner, "Gone", "member", "gone@example.test")
        .await;
    let cookie = lab.join(&named, &[]).await.is(303).cookie("zack_session");
    lab.get("/api/v1/ops", &cookie).await.is(200);
    lab.done().await;
}

// Coming back after a removal

/// What Noor keeps to herself, one of every kind.
struct Kept {
    issue: Id,
    contact: Id,
    view: Id,
    question: Id,
    talk: Id,
}
impl Lab {
    /// The same database behind a server with other settings.
    async fn again(&self, config: ServerConfig) -> Router {
        let mut core = Core::new(self.runtime().await, Some(VaultRoot::new(1, [42; 32])));
        core.public_origin = ORIGIN.into();
        let config = ServerConfig {
            workspace: Some(self.ws),
            ..config
        };
        build_router_with(Arc::new(core), config)
    }
    async fn keep(&self, noor: Id, cookie: &str, finn: &str) -> Kept {
        let kept = Kept {
            issue: Id::new_v4(),
            contact: Id::new_v4(),
            view: Id::new_v4(),
            question: Id::new_v4(),
            talk: Id::new_v4(),
        };
        let project = Id::new_v4();
        let agent = self.agent(cookie).await;
        for (op, input) in [
            (
                "issue.create",
                json!({ "id": kept.issue, "mode": "commit",
                "fields": { "title": "Medical note", "body": "diagnosis", "scope": "private" } }),
            ),
            (
                "issue.create",
                json!({ "id": Id::new_v4(), "mode": "commit", "fields": { "title": "For everybody" } }),
            ),
            (
                "page.save",
                json!({ "id": Id::new_v4(), "expected": "0", "slug": "noor-diary", "title": "Diary",
                "markdown": "diagnosis", "purpose": "knowledge", "scope": "private" }),
            ),
            (
                "key.collection",
                json!({ "id": Id::new_v4(), "expected": "0", "slug": "noor-personal",
                "purpose": "own", "visible_to": [], "writers": [noor], "approvers": [noor] }),
            ),
            (
                "project.save",
                json!({ "id": project, "expected": "0", "name": "Shop", "slug": "shop", "tier": "firma", "health": "on_track", "archived": false }),
            ),
            (
                "contact.save",
                json!({ "id": kept.contact, "expected": "0", "project": project,
                "name": "Doctor", "scope": "private" }),
            ),
            (
                "view.save",
                json!({ "id": kept.view, "expected": "0", "name": "Doctors", "filter": {},
                "layout": "list", "visibility": "private" }),
            ),
        ] {
            let done = self.own_op(cookie, op, input).await;
            assert_eq!(done.status, 200, "{op}: {}", done.body);
        }
        let ask = |id: Id| json!({ "id": id, "to": noor, "question": "What did the doctor say?", "deadline": "2099-01-01T00:00:00Z" });
        self.op(&agent, "request.ask", ask(kept.question))
            .await
            .is(200);
        self.own_op(finn, "request.ask", ask(kept.talk))
            .await
            .is(200);
        kept
    }
    /// Everything of it that this browser gets to see.
    async fn sees(&self, cookie: &str, kept: &Kept) -> Vec<&'static str> {
        let mut seen = vec![];
        let issue = self.get(&format!("/issues/{}", kept.issue), cookie).await;
        if issue.status == 200 {
            seen.push("issue");
        }
        if self.get("/wiki/noor-diary", cookie).await.status == 200 {
            seen.push("page");
        }
        for (name, op, input, word) in [
            (
                "issues",
                "issue.list",
                json!({ "limit": 100 }),
                "Medical note",
            ),
            (
                "search",
                "search",
                json!({ "query": "diagnosis" }),
                "**diagnosis**",
            ),
            ("keys", "key.list", json!({}), "noor-personal"),
            (
                "contacts",
                "contact.list",
                json!({ "limit": 100 }),
                "Doctor",
            ),
            ("history", "event.list", json!({ "limit": 100 }), "Medical"),
        ] {
            let found = self.own_op(cookie, op, input).await.is(200);
            if found.body.contains(word) {
                seen.push(name);
            }
        }
        let asked = self
            .own_op(cookie, "request.list", json!({ "limit": 100 }))
            .await
            .is(200);
        if asked.body.contains(&kept.question.to_string()) {
            seen.push("question");
        }
        if asked.body.contains(&kept.talk.to_string()) {
            seen.push("talk");
        }
        let all = self.get("/api/v1/sync?since=0&limit=500", cookie).await;
        let all = all.is(200).body;
        for (name, id) in [
            ("replica issue", kept.issue),
            ("replica contact", kept.contact),
            ("replica view", kept.view),
            ("replica question", kept.question),
        ] {
            if all.contains(&id.to_string()) {
                seen.push(name);
            }
        }
        seen
    }
    async fn relink(&self, who: Id, owner: &str, fields: &[(&str, &str)]) -> String {
        let mut all = vec![("action", "link")];
        all.extend_from_slice(fields);
        let shown = self.act(&format!("/people/{who}"), owner, &all).await;
        shown.is(200).link()
    }
    async fn remove(&self, who: Id, cookie: &str) {
        self.act(
            &format!("/people/{who}"),
            cookie,
            &[("action", "remove_now")],
        )
        .await
        .is(303);
    }
    /// Signs in on the front page of this server with the code that the mail would carry.
    async fn by_code(&self, email: &str) -> Res {
        let front = self.get("/", "").await.is(200);
        let (csrf, pre) = (front.hidden("csrf"), front.cookie("zack_pre"));
        let fields = [
            ("csrf", csrf.as_str()),
            ("action", "email"),
            ("email", email),
        ];
        let sent = self.submit("/", &pre, &fields).await.is(200);
        self.code("/", &pre, &sent).await
    }
    async fn code(&self, path: &str, pre: &str, sent: &Res) -> Res {
        let challenge = sent.hidden("challenge");
        let digest: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT verifier_digest FROM auth_challenges WHERE id=$1")
                .bind(challenge.parse::<Id>().unwrap())
                .fetch_optional(&self.pool)
                .await
                .unwrap();
        let code = digest.map_or("000000".into(), |digest| {
            mailed_code(challenge.parse().unwrap(), &digest)
        });
        let csrf = sent.hidden("csrf");
        let fields = [
            ("csrf", csrf.as_str()),
            ("action", "verify"),
            ("challenge", challenge.as_str()),
            ("otp", code.as_str()),
        ];
        self.submit(path, pre, &fields).await
    }
}
const ALL: [&str; 13] = [
    "issue",
    "page",
    "issues",
    "search",
    "keys",
    "contacts",
    "history",
    "question",
    "talk",
    "replica issue",
    "replica contact",
    "replica view",
    "replica question",
];

/// An owner can remove somebody and open the new invitation themselves. That makes them a member by
/// that name, and shows them nothing the person kept to themselves.
#[tokio::test]
async fn a_link_never_opens_what_a_removed_person_kept() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let (noor, session) = lab.colleague(&owner, "Noor", "member").await;
    let (_, finn) = lab.colleague(&owner, "Finn", "member").await;
    let kept = lab.keep(noor, &session, &finn).await;
    assert_eq!(lab.sees(&session, &kept).await, ALL);
    let before = lab.sees(&owner, &kept).await;
    assert_eq!(before, [""; 0], "what the owner sees");
    // What an import kept for her alone is hers as well. No page shows it yet.
    sqlx::query("INSERT INTO legacy_records(workspace_id,id,source_table,source_id,private_to,data) VALUES($1,$2,'notes','1',$3,'{}')")
        .bind(lab.ws)
        .bind(Id::new_v4())
        .bind(noor)
        .execute(&lab.pool)
        .await
        .unwrap();
    let reader = lab.runtime().await;
    let archive = async |who: Id| {
        let mut tx = reader.begin().await.unwrap();
        sqlx::query(
            "SELECT set_config('zack.workspace_id',$1,true),set_config('zack.actor_id',$2,true)",
        )
        .bind(lab.ws.to_string())
        .bind(who.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM legacy_records")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        n
    };
    assert_eq!(archive(noor).await, 1);
    lab.remove(noor, &owner).await;
    let path = lab.relink(noor, &owner, &[]).await;
    let thief = lab.join(&path, &[]).await.is(303).cookie("zack_session");
    assert_eq!(lab.sees(&thief, &kept).await, [""; 0]);
    assert_eq!(archive(noor).await, 0);
    // The same person for everybody else: the shared work is there, under the same name.
    lab.get("/", &thief)
        .await
        .is(200)
        .says("For everybody")
        .says("stay closed until the address you had then is confirmed");
    let mine = "SELECT count(*) FROM issues i JOIN actors a ON a.id=i.creator_id WHERE a.name='Noor' AND title='For everybody'";
    assert_eq!(lab.count(mine).await, 1);
    let own = format!("/people/{noor}");
    let page =
        lab.get(&own, &owner).await.is(200).says(
            "Private things of before stay closed until <b>noor@example.test</b> is confirmed.",
        );
    check_page("person, closed", &page);
    // They can keep new things to themselves, even under a name that was taken.
    let page = |id: Id, text: &str| {
        json!({ "id": id, "expected": "0", "slug": "noor-diary", "title": "Diary",
        "markdown": text, "purpose": "knowledge", "scope": "private" })
    };
    lab.own_op(&thief, "page.save", page(Id::new_v4(), "a new start"))
        .await
        .is(200);
    // Removing and inviting once more changes nothing about it.
    lab.remove(noor, &owner).await;
    let path = lab.relink(noor, &owner, &[]).await;
    let thief = lab.join(&path, &[]).await.is(303).cookie("zack_session");
    let agent = lab.agent(&thief).await;
    assert_eq!(lab.sees(&thief, &kept).await, [""; 0]);

    // Whoever runs the server can let the person in. Everybody who came by a link is out then.
    let pool = lab.runtime().await;
    let link = people::sign_in_link(&pool, ORIGIN, lab.ws, Some("noor@example.test"))
        .await
        .unwrap();
    // Also while they are signed in already.
    let path = link.strip_prefix(ORIGIN).unwrap();
    let page = lab.get(path, &thief).await.is(200).says("Sign in as Noor");
    let real = lab
        .join_from(&page, path, &[("email", "noor@example.test")])
        .await
        .is(303)
        .cookie("zack_session");
    assert_eq!(lab.sees(&real, &kept).await, ALL);
    assert_eq!(archive(noor).await, 1);
    lab.get("/api/v1/ops", &thief).await.is(401);
    lab.op(&agent, "directory", json!({})).await.is(401);
    // Both diaries are there, and the page about the person has nothing more to say.
    let diaries = "SELECT count(DISTINCT p.slug) FROM pages p JOIN actors a ON a.id=p.owner_id WHERE a.name='Noor' AND p.title='Diary'";
    assert_eq!(lab.count(diaries).await, 2);
    let page = lab.get(&own, &owner).await.is(200);
    assert!(!page.body.contains("Private things of before"));
    assert_eq!(lab.sees(&owner, &kept).await, [""; 0]);
    lab.done().await;
}

/// The mailbox is the proof: at once where the server mails codes, later where it learns to.
#[tokio::test]
async fn the_mailbox_opens_what_a_link_does_not() {
    let mut lab = Lab::new().await;
    let owner = lab.owner().await;
    let (noor, session) = lab.colleague(&owner, "Noor", "member").await;
    let (_, finn) = lab.colleague(&owner, "Finn", "member").await;
    let kept = lab.keep(noor, &session, &finn).await;
    lab.remove(noor, &owner).await;
    let path = lab.relink(noor, &owner, &[]).await;
    let thief = lab.join(&path, &[]).await.is(303).cookie("zack_session");
    assert_eq!(lab.sees(&thief, &kept).await, [""; 0]);
    lab.router = lab.again(mail()).await;
    let real = lab.by_code("noor@example.test").await.is(303);
    let real = real.cookie("zack_session");
    assert_eq!(lab.sees(&real, &kept).await, ALL);
    lab.get("/api/v1/ops", &thief).await.is(401);

    // Invited once more, the code for the link is that proof.
    lab.remove(noor, &owner).await;
    let path = lab.relink(noor, &owner, &[]).await;
    let page = lab.get(&path, "").await.is(200);
    let sent = lab.join_from(&page, &path, &[]).await.is(200);
    let pre = page.cookie("zack_pre");
    let real = lab.code(&path, &pre, &sent).await.is(303);
    assert_eq!(lab.sees(&real.cookie("zack_session"), &kept).await, ALL);

    // With another address they are back, and only the old one opens the rest.
    lab.remove(noor, &owner).await;
    let path = lab
        .relink(noor, &owner, &[("email", "New@Example.test")])
        .await;
    let page = lab.get(&path, "").await.is(200).says("new@example.test");
    let sent = lab.join_from(&page, &path, &[]).await.is(200);
    let pre = page.cookie("zack_pre");
    let other = lab.code(&path, &pre, &sent).await.is(303);
    let other = other.cookie("zack_session");
    assert_eq!(lab.sees(&other, &kept).await, [""; 0]);
    let again = lab.by_code("new@example.test").await.is(303);
    let seen = lab.sees(&again.cookie("zack_session"), &kept).await;
    assert_eq!(seen, [""; 0]);
    // Nobody else gets the address that opens it.
    let open = lab.invite(&owner, "Zoe", "member", "").await;
    lab.join(&open, &[("email", "noor@example.test")])
        .await
        .is(409);
    let real = lab.by_code("noor@example.test").await.is(303);
    assert_eq!(lab.sees(&real.cookie("zack_session"), &kept).await, ALL);
    lab.get("/api/v1/ops", &other).await.is(401);
    lab.done().await;
}

// Keys of a removed person

/// Collections go to somebody who could already open them, never to whoever removes, and the page
/// says so before.
#[tokio::test]
async fn keys_go_to_somebody_who_had_them() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let mara = lab.person("Mara").await;
    let (finn, finns) = lab.colleague(&owner, "Finn", "member").await;
    let (zoe, _) = lab.colleague(&owner, "Zoe", "member").await;
    let (noor, session) = lab.colleague(&owner, "Noor", "owner").await;
    let collection = |slug: &str, see: &[Id], write: &[Id], approve: &[Id]| {
        json!({ "id": Id::new_v4(), "expected": "0", "slug": slug, "purpose": "x",
            "visible_to": see, "writers": write, "approvers": approve })
    };
    for input in [
        collection("between", &[finn], &[noor], &[noor, finn]),
        // Zoe writes, Finn approves, and Mara has only seen the names.
        collection("team", &[mara], &[noor, zoe], &[noor, finn]),
        // Finn has been here longer than Zoe.
        collection("writers", &[mara], &[noor, zoe, finn], &[noor]),
        collection("deploy", &[mara], &[noor], &[noor]),
        collection("alone", &[], &[noor], &[noor]),
        collection("hers", &[], &[noor], &[noor, mara]),
    ] {
        lab.own_op(&session, "key.collection", input).await.is(200);
    }
    // One that belongs to her agent, as older ones may, goes the same way.
    lab.agent(&session).await;
    lab.exec(
        "UPDATE key_collections SET owner_id=(SELECT id FROM actors WHERE kind='agent') WHERE slug='writers'",
    )
    .await;
    let listed = async |cookie: &str| {
        let list = lab.own_op(cookie, "key.list", json!({})).await.is(200);
        let mut slugs: Vec<String> = list.json()["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["slug"].as_str().unwrap().to_owned())
            .collect();
        slugs.sort();
        slugs
    };
    let before = listed(&owner).await;
    assert_eq!(before, ["deploy", "hers", "team", "writers"]);
    let own = format!("/people/{noor}");
    let page = lab.act(&own, &owner, &[("action", "remove")]).await;
    check_page("remove with keys", &page);
    let page = page
        .is(200)
        .says("3 collections go to Finn.")
        .says("<b>hers</b> goes to you.")
        .says("Only Noor can open <b>deploy</b> and 1 more. Ask them to add somebody first, or they stay closed.");
    // Names the owner never saw stay unsaid.
    assert!(!page.body.contains("<b>between") && !page.body.contains("<b>alone"));
    let page = lab.act(&own, &session, &[("action", "remove")]).await;
    page.is(200).says(
        "Only you can open <b>alone</b> and <b>deploy</b>. Add somebody first, or they stay closed.",
    );

    // She goes by herself. The result is the same as if somebody had removed her.
    lab.remove(noor, &session).await;
    let after: Vec<(String, Id, bool)> = sqlx::query_as(
        "SELECT slug,owner_id,$1=ANY(visible_to||writers||approvers) FROM key_collections ORDER BY slug",
    )
    .bind(noor)
    .fetch_all(&lab.pool)
    .await
    .unwrap();
    let expect = [
        ("alone", noor, true),
        ("between", finn, false),
        ("deploy", noor, true),
        ("hers", mara, false),
        ("team", finn, false),
        ("writers", finn, false),
    ];
    let expect: Vec<_> = expect.map(|(s, o, m)| (s.to_owned(), o, m)).into();
    assert_eq!(after, expect);
    assert_eq!(listed(&owner).await, before, "nobody sees more than before");
    assert_eq!(
        listed(&finns).await,
        ["between", "team", "writers"],
        "nor does whoever owns them now"
    );
    let team = lab.own_op(&finns, "key.list", json!({})).await.json();
    let team = team["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["slug"] == "team")
        .unwrap()
        .clone();
    let input = json!({ "id": team["id"], "expected": team["rev"], "slug": "team", "purpose": "y",
        "visible_to": [mara], "writers": [zoe], "approvers": [finn] });
    lab.own_op(&finns, "key.collection", input).await.is(200);
    // Owning the workspace opens no closed collection, also not for somebody who knows its number.
    for slug in ["deploy", "alone"] {
        let (id, rev): (Id, i64) =
            sqlx::query_as("SELECT id,rev FROM key_collections WHERE slug=$1")
                .bind(slug)
                .fetch_one(&lab.pool)
                .await
                .unwrap();
        let input = json!({ "id": id, "expected": rev.to_string(), "slug": slug, "purpose": "x",
            "visible_to": [mara], "writers": [mara], "approvers": [mara] });
        lab.own_op(&owner, "key.collection", input).await.is(403);
    }
    // Whoever comes back by a link has no say over the closed ones either.
    let path = lab.relink(noor, &owner, &[]).await;
    let back = lab.join(&path, &[]).await.is(303).cookie("zack_session");
    assert_eq!(listed(&back).await, [""; 0]);
    lab.done().await;
}

/// The server of a company has a certificate, and its cookies have other names than a local one.
#[tokio::test]
async fn joining_works_over_https() {
    let mut lab = Lab::new().await;
    let start = lab.start_link().await;
    let mut core = Core::new(lab.runtime().await, Some(VaultRoot::new(1, [42; 32])));
    core.public_origin = "https://zack.example.test".into();
    let config = ServerConfig {
        workspace: Some(lab.ws),
        ..ServerConfig::default()
    };
    lab.router = build_router_with(Arc::new(core), config);
    let join = async |path: &str, fields: &[(&str, &str)]| {
        let page = lab.get(path, "").await.is(200);
        let csrf = page.hidden("csrf");
        let mut all = vec![("csrf", csrf.as_str()), ("action", "join")];
        all.extend_from_slice(fields);
        let done = lab
            .submit(path, &page.cookie("__Host-zack_pre"), &all)
            .await;
        done.is(303).cookie("__Host-zack_session")
    };
    let owner = join(&start, &ME).await;
    let fields = [
        ("action", "invite"),
        ("name", "Noor"),
        ("role", "member"),
        ("email", ""),
    ];
    let page = lab.act("/people", &owner, &fields).await.is(200);
    let link = "https://zack.example.test/join/";
    let at = page.body.find(link).expect("a link") + link.len();
    let token = page.body[at..].split(['<', '"']).next().unwrap();
    let noor = join(&format!("/join/{token}"), &[("email", "noor@example.test")]).await;
    lab.get("/people", &noor).await.is(200);
    lab.done().await;
}

// Addresses

#[tokio::test]
async fn an_address_belongs_to_one_person() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let open = lab.invite(&owner, "Open", "member", "").await;
    // One that was entered by hand in another spelling, before links existed.
    let (case, _) = lab.colleague(&owner, "Case", "member").await;
    lab.exec("UPDATE actors SET verified_email='Case@Example.test' WHERE name='Case'")
        .await;
    lab.remove(case, &owner).await;
    let back = lab.relink(case, &owner, &[]).await;
    let taken = async |email: &str| {
        let refused = lab.join(&open, &[("email", email)]).await;
        assert_eq!(refused.status, 409, "{email}: {}", refused.body);
    };
    taken("case@example.test").await;
    lab.join(&back, &[]).await.is(303);
    let email =
        "SELECT count(*) FROM actors WHERE name='Case' AND verified_email='case@example.test'";
    assert_eq!(lab.count(email).await, 1);
    // Promised to somebody whose link is still open.
    let bob = lab
        .invite(&owner, "Bob", "member", "Bob@example.test")
        .await;
    taken("bob@example.test").await;
    // Of somebody who was removed, before and after they are invited again.
    let (noor, _) = lab.colleague(&owner, "Noor", "member").await;
    lab.remove(noor, &owner).await;
    taken("noor@example.test").await;
    let path = lab.relink(noor, &owner, &[]).await;
    taken("noor@example.test").await;
    lab.join(&path, &[]).await.is(303);
    lab.join(&bob, &[]).await.is(303);
    // An owner cannot give one away twice either.
    lab.remove(noor, &owner).await;
    let own = format!("/people/{noor}");
    let fields = [("action", "link"), ("email", "bob@example.test")];
    lab.act(&own, &owner, &fields).await.is(409);
    lab.join(&open, &[("email", "open@example.test")])
        .await
        .is(303);
    lab.done().await;
}

// What waited for a removed person

#[tokio::test]
async fn what_waited_for_a_removed_person_goes_back() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let (noor, session) = lab.colleague(&owner, "Noor", "member").await;
    let (_, finn) = lab.colleague(&owner, "Finn", "member").await;
    lab.exec("UPDATE actors SET capabilities='{print}'").await;
    let (question, work, named) = (Id::new_v4(), Id::new_v4(), Id::new_v4());
    let until = "2099-01-01T00:00:00Z";
    let handoff = |id: Id, more: Value| {
        let mut input = json!({ "id": id, "domain": "print", "need": "a poster", "reason": "fair",
            "success": "it hangs", "form": "text", "deadline": until });
        for (key, value) in more.as_object().unwrap() {
            input[key] = value.clone();
        }
        input
    };
    let ask = json!({ "id": question, "to": noor, "question": "Approve?", "deadline": until });
    lab.own_op(&owner, "request.ask", ask).await.is(200);
    for input in [
        handoff(work, json!({ "capability": "print" })),
        handoff(named, json!({ "target": noor })),
    ] {
        lab.own_op(&owner, "request.handoff", input).await.is(200);
    }
    // She took one of them.
    let input = json!({ "id": work, "expected": "1" });
    let taken = lab.own_op(&session, "request.claim", input).await.is(200);
    assert_eq!(taken.json()["data"]["state"], "released");
    // An agent that was switched off before still counts as hers.
    let agent = lab.agent(&session).await;
    lab.exec("UPDATE actors SET enabled=false WHERE kind='agent'")
        .await;
    lab.remove(noor, &owner).await;
    lab.op(&agent, "directory", json!({})).await.is(401);
    let live = "SELECT count(*) FROM connections c JOIN actors a ON a.id=c.actor_id
        WHERE c.revoked_at IS NULL AND a.kind='agent'";
    assert_eq!(lab.count(live).await, 0);

    let list = lab
        .own_op(&owner, "request.list", json!({ "limit": 100 }))
        .await
        .is(200)
        .json();
    let find = |id: Id| {
        let all = list["data"]["items"].as_array().unwrap();
        all.iter()
            .find(|r| r["id"] == json!(id))
            .unwrap_or_else(|| panic!("{id} in {list}"))
            .clone()
    };
    for id in [question, named] {
        let ended = find(id);
        assert_eq!(ended["state"], "rejected");
        assert_eq!(ended["outcome"]["text"], "Noor is no longer here.");
    }
    assert_eq!(find(work)["state"], "open");
    // Somebody else takes it now, and the client of the owner hears of all of it.
    let input = json!({ "id": work, "expected": find(work)["rev"] });
    lab.own_op(&finn, "request.claim", input).await.is(200);
    lab.get("/api/v1/sync?since=0&limit=500", &owner)
        .await
        .is(200)
        .says("Noor is no longer here.");
    lab.done().await;
}

// Links and codes, once more

#[tokio::test]
async fn an_expired_link_is_not_shown_again() {
    let lab = Lab::new().await;
    let owner = lab.owner().await;
    let page = lab.get("/people", &owner).await.is(200);
    let (csrf, number) = (page.hidden("csrf"), page.hidden("challenge"));
    let fields = [
        ("csrf", csrf.as_str()),
        ("challenge", number.as_str()),
        ("action", "invite"),
        ("name", "Noor"),
        ("role", "member"),
    ];
    lab.submit("/people", &owner, &fields).await.is(200).link();
    lab.exec("UPDATE invites SET expires_at=now()-interval '1 second' WHERE accepted_at IS NULL")
        .await;
    let late = lab.submit("/people", &owner, &fields).await.is(409);
    assert!(!late.body.contains("/join/"));
    lab.done().await;
}

#[tokio::test]
async fn a_code_counts_once_and_joining_leads_on() {
    let lab = Lab::with(mail(), false).await;
    let start = lab.start_link().await;
    // The two kinds of links do not open each other's page.
    let swapped = start.replacen("/start/", "/join/", 1);
    lab.get(&swapped, "").await.is(404).says(GONE);
    let owner = lab.join(&start, &ME).await.is(303).cookie("zack_session");
    let path = lab.invite(&owner, "Noor", "member", "").await;
    let page = lab.get(&path, "").await.is(200);
    let pre = page.cookie("zack_pre");
    let email = [("email", "noor@example.test")];
    let sent = lab.join_from(&page, &path, &email).await.is(200);
    let done = lab.code(&path, &pre, &sent).await.is(303);
    let state: String = sqlx::query_scalar("SELECT state FROM auth_challenges WHERE id=$1")
        .bind(sent.hidden("challenge").parse::<Id>().unwrap())
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    assert_eq!(state, "consumed");
    // A second press of the same button is still the first.
    lab.code(&path, &pre, &sent).await.is(303);
    // Where they land there is a way into Zack, not only to a program.
    let next = done.header("location").to_owned();
    let cookie = done.cookie("zack_session");
    let next = lab.get(&next, &cookie).await.is(200);
    check_page("joined", &next);
    next.says("href=\"/\"").says("zack connect --url");
    lab.done().await;
}

// Which workspace

/// A login that owns the tables and is bound by row security, as managed databases hand out.
struct Managed {
    admin: String,
    name: String,
    role: String,
    pool: PgPool,
}
impl Managed {
    async fn new() -> Self {
        let admin = std::env::var("DATABASE_URL").expect("live DATABASE_URL");
        let id = Id::new_v4().simple().to_string();
        let (name, role) = (format!("zack_managed_{id}"), format!("zack_own_{id}"));
        let root = PgPool::connect(&admin).await.unwrap();
        // The role that serves requests is the same for every database of a cluster.
        drop(database().await);
        for sql in [
            format!("CREATE ROLE {role} LOGIN PASSWORD 'own' NOSUPERUSER NOBYPASSRLS"),
            format!("GRANT zack_runtime TO {role}"),
            format!("CREATE DATABASE {name} OWNER {role}"),
        ] {
            sqlx::query(&sql).execute(&root).await.unwrap();
        }
        let options = admin.parse::<PgConnectOptions>().unwrap().database(&name);
        let pool = PgPool::connect_with(options).await.unwrap();
        Self {
            admin,
            name,
            role,
            pool,
        }
    }
    /// The server as `docs/DEPLOY.md` sets it up, with one login for the tables and its role for
    /// requests.
    fn program(&self) -> tokio::process::Command {
        let mut program = program(&self.admin, &self.name);
        let (_, rest) = self.admin.split_once("://").unwrap();
        let at = rest.split_once('@').unwrap().1;
        let old = self.admin.parse::<PgConnectOptions>().unwrap();
        let old = old.get_database().unwrap().to_owned();
        let at = at.replacen(&format!("/{old}"), &format!("/{}", self.name), 1);
        let url = format!("postgres://{}:own@{at}", self.role);
        let mark = if url.contains('?') { '&' } else { '?' };
        program
            .env(
                "DATABASE_URL",
                format!("{url}{mark}options[role]=zack_runtime"),
            )
            .env("MIGRATION_DATABASE_URL", &url);
        program
    }
    /// What an import leaves behind: a workspace with people that no link made.
    async fn import(&self, slug: &str) -> Id {
        let id: Id = sqlx::query_scalar("INSERT INTO workspaces(slug) VALUES($1) RETURNING id")
            .bind(slug)
            .fetch_one(&self.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO actors(workspace_id,name,handle,kind,role,verified_email) VALUES($1,'Alice','alice','human','owner','alice@'||$2||'.test')")
            .bind(id)
            .bind(slug)
            .execute(&self.pool)
            .await
            .unwrap();
        id
    }
    async fn done(self) {
        self.pool.close().await;
        let root = PgPool::connect(&self.admin).await.unwrap();
        for sql in [
            format!("DROP DATABASE {} WITH (FORCE)", self.name),
            format!("DROP ROLE {}", self.role),
        ] {
            sqlx::query(&sql).execute(&root).await.unwrap();
        }
    }
}
async fn front(origin: &str) -> String {
    let page = reqwest::get(format!("{origin}/")).await.unwrap();
    page.text().await.unwrap()
}
const NOBODY: &str = "Nobody is here yet";

#[tokio::test]
async fn an_imported_server_never_prints_an_owners_link() {
    let lab = Managed::new().await;
    // The first start comes before the import.
    let server = start(lab.program()).await;
    let link = server.link.clone().expect("a link in the log");
    assert!(front(&server.origin).await.contains(NOBODY));
    let imported = lab.import("shop").await;
    // The running server notices by itself, and the link it printed is worth nothing now.
    assert!(!front(&server.origin).await.contains(NOBODY));
    let status = reqwest::get(&link).await.unwrap().status();
    assert_eq!(status, 404);
    drop(server);
    let home = "SELECT workspace_id FROM installation";
    for next in [
        // A copy that says something older, as a restored backup may.
        "UPDATE installation SET workspace_id=(SELECT id FROM workspaces WHERE id<>$1)",
        // An import into a database that no server ever used.
        "DELETE FROM installation WHERE workspace_id=$1",
        "SELECT $1::uuid",
    ] {
        let server = start(lab.program()).await;
        assert_eq!(server.link, None, "the start before {next}");
        let found: Option<Id> = sqlx::query_scalar(home).fetch_one(&lab.pool).await.unwrap();
        assert_eq!(found, Some(imported));
        assert!(!front(&server.origin).await.contains(NOBODY));
        drop(server);
        sqlx::query(next)
            .bind(imported)
            .execute(&lab.pool)
            .await
            .unwrap();
    }
    // The machine of the server finds the same one, without any start in between.
    let said = lab.program().arg("--sign-in-link").output().await.unwrap();
    let error = String::from_utf8_lossy(&said.stderr);
    assert!(said.status.success(), "{error}");
    lab.done().await;
}

#[tokio::test]
async fn several_workspaces_with_people_are_never_guessed() {
    let lab = Managed::new().await;
    drop(start(lab.program()).await);
    // The oldest is empty, and two others are in use.
    let (one, _) = (lab.import("one").await, lab.import("two").await);
    let whole = || program(&lab.admin, &lab.name);
    let bypass = |mut program: tokio::process::Command| {
        let url = program
            .as_std()
            .get_envs()
            .find(|(name, _)| *name == "MIGRATION_DATABASE_URL")
            .unwrap()
            .1
            .unwrap()
            .to_owned();
        program.env("DATABASE_URL", url);
        program
    };
    for program in [lab.program(), bypass(whole())] {
        let server = start(program).await;
        assert_eq!(server.link, None);
        assert!(
            server.said.contains("Set ZACK_WORKSPACE_ID"),
            "{}",
            server.said
        );
        assert!(!front(&server.origin).await.contains(NOBODY));
        let http = reqwest::Client::new();
        let key = keys::b64(&[7; 32]);
        let challenge = keys::b64(&keys::sha256(VERIFIER.as_bytes()));
        let body = form(&[
            ("client_id", "zack-cli"),
            ("label", "laptop"),
            ("proof_public_key", &key),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]);
        let asked = http
            .post(format!("{}/oauth/device/code", server.origin))
            .header("content-type", FORM)
            .body(body)
            .send()
            .await
            .unwrap();
        let asked = asked.text().await.unwrap();
        assert!(!asked.contains("sign_in_first"), "{asked}");
    }
    // Named, it is that one. An empty one next to people gets no owner's link either.
    let mut named = lab.program();
    named.env("ZACK_WORKSPACE_ID", one.to_string());
    let server = start(named).await;
    assert_eq!(server.link, None);
    assert!(!server.said.contains("Set ZACK_WORKSPACE_ID"));
    drop(server);
    let empty: Id = sqlx::query_scalar(
        "SELECT id FROM workspaces w WHERE NOT EXISTS(SELECT FROM actors a WHERE a.workspace_id=w.id)",
    )
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    let mut wrong = lab.program();
    wrong.env("ZACK_WORKSPACE_ID", empty.to_string());
    assert_eq!(start(wrong).await.link, None);
    lab.done().await;
}

// The real process

struct Server {
    child: tokio::process::Child,
    /// Held open, because the server goes on writing to its log.
    _log: (
        tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
        tokio::process::ChildStderr,
    ),
    link: Option<String>,
    said: String,
    origin: String,
}
/// The program with the settings of a server, and nothing else from around it.
fn program(admin: &str, database: &str) -> tokio::process::Command {
    let options = admin.parse::<PgConnectOptions>().unwrap();
    let old = options.get_database().unwrap().to_owned();
    let url = admin.replacen(&format!("/{old}"), &format!("/{database}"), 1);
    let mark = if url.contains('?') { '&' } else { '?' };
    let mut program = tokio::process::Command::new(env!("CARGO_BIN_EXE_zack-server"));
    program
        .env_clear()
        .env(
            "DATABASE_URL",
            format!("{url}{mark}options[role]=zack_runtime"),
        )
        .env("MIGRATION_DATABASE_URL", &url)
        .env(
            "ZACK_REQUEST_SECRET_KEY",
            "KioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKio=",
        )
        .env("ZACK_BIND_ADDR", "127.0.0.1:0")
        .env("NO_COLOR", "1")
        // Whoever turns the log down still has to be able to start.
        .env("RUST_LOG", "zack_server=info,warn")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    program
}
async fn boot(admin: &str, database: &str) -> Server {
    start(program(admin, database)).await
}
async fn start(mut program: tokio::process::Command) -> Server {
    let mut child = program.spawn().unwrap();
    let mut said = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut errors = child.stderr.take().unwrap();
    let origin = tokio::time::timeout(Duration::from_secs(60), async {
        let mut all = String::new();
        while let Some(line) = said.next_line().await.unwrap() {
            if let Some((_, address)) = line.split_once("listening address=") {
                return format!("http://{}", address.trim());
            }
            all += &format!("{line}\n");
        }
        panic!("it did not start:\n{all}");
    })
    .await
    .unwrap();
    // The link comes before the server says that it listens.
    let mut bytes = vec![0; 4096];
    let n = tokio::time::timeout(Duration::from_millis(500), errors.read(&mut bytes))
        .await
        .map_or(0, Result::unwrap);
    let text = String::from_utf8_lossy(&bytes[..n]).into_owned();
    let link = text
        .split_whitespace()
        .find(|word| word.contains("/start/"))
        .map(str::to_owned);
    Server {
        child,
        _log: (said, errors),
        link,
        said: text,
        origin,
    }
}

#[tokio::test]
async fn an_empty_database_becomes_a_server_with_an_owner() {
    let (admin, database, pool) = database().await;
    let server = boot(&admin, &database).await;
    let first = server.link.expect("a link in the log");
    assert!(first.starts_with(&format!("{}/start/", server.origin)));
    drop(server.child);
    // A new start replaces it.
    let server = boot(&admin, &database).await;
    let link = server.link.clone().expect("a new link");
    assert_ne!(link.rsplit('/').next(), first.rsplit('/').next());
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let old = format!(
        "{}/start/{}",
        server.origin,
        first.rsplit('/').next().unwrap()
    );
    assert_eq!(http.get(old).send().await.unwrap().status(), 404);
    let page = http.get(&link).send().await.unwrap();
    assert_eq!(page.status(), 200);
    let pre = page.headers()["set-cookie"].to_str().unwrap();
    let pre = pre.split(';').next().unwrap().to_owned();
    let body = page.text().await.unwrap();
    let csrf = body
        .split("name=\"csrf\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let fields = [("csrf", csrf.as_str()), ("action", "join"), ME[0], ME[1]];
    let done = http
        .post(&link)
        .header("cookie", pre)
        .header("origin", &server.origin)
        .header("content-type", FORM)
        .body(form(&fields))
        .send()
        .await
        .unwrap();
    assert_eq!(done.status(), 303);
    drop(server.child);
    // Once somebody is there, no start prints a link.
    let server = boot(&admin, &database).await;
    assert_eq!(server.link, None);
    // The same program next to it lets the owner back in. The running server knows the link.
    let said = program(&admin, &database)
        .arg("--sign-in-link")
        .output()
        .await
        .unwrap();
    let link = String::from_utf8(said.stdout).unwrap();
    assert!(said.status.success(), "{link}");
    assert_eq!(link.lines().count(), 1, "nothing but the link: {link}");
    let path = link.trim().rsplit_once("/join/").expect("a link").1;
    let page = http.get(format!("{}/join/{path}", server.origin));
    let page = page.send().await.unwrap();
    assert_eq!(page.status(), 200);
    assert!(page.text().await.unwrap().contains("Sign in as Mara"));
    let said = program(&admin, &database)
        .args(["--sign-in-link", "nobody@example.test"])
        .output()
        .await
        .unwrap();
    assert!(!said.status.success() && said.stdout.is_empty());
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
    drop(server.child);
    pool.close().await;
    let root = PgPool::connect(&admin).await.unwrap();
    sqlx::query(&format!("DROP DATABASE {database} WITH (FORCE)"))
        .execute(&root)
        .await
        .unwrap();
}
