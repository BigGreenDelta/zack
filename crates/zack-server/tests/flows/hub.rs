//! Services over MCP: a person signs in on the page, and agents use what they were given. The other
//! side is a real MCP server with a real sign-in, over TLS, that writes down what reaches it.
use super::{key_calls::Pki, *};
use axum::{
    Form, Json,
    extract::State,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing,
};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerConfig as Speaks,
    },
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
};
use tokio::{net::TcpListener, sync::Notify, time::Instant};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use zack_server::outside::Outside;

const SECRET: &str = "client-secret/CANARY+771";
const HOSTS: [&str; 6] = [
    "mcp.railway.com",
    "backboard.railway.com",
    "mcp.context7.com",
    "oauth2.googleapis.com",
    "gmailmcp.googleapis.com",
    "other.test",
];
const GOOGLE: &str = "123-abc.apps.googleusercontent.com";

/// What the service knows and what happened to it.
struct World {
    tools: Vec<Value>,
    /// Where the service says that people sign in.
    signs_in_at: String,
    /// Seconds that a token lasts.
    lasts: u64,
    /// The token that works, and since when.
    token: String,
    since: Instant,
    refresh: String,
    /// It takes no renewal any more.
    ended: bool,
    renewals: usize,
    /// An old refresh token came a second time.
    replayed: bool,
    /// The challenge that a sign-in began with, for its code.
    challenge: String,
    registered: Vec<Value>,
    calls: Vec<(String, Value)>,
    /// Every request for MCP, with what stood in `authorization`.
    asked: Vec<String>,
    google: Google,
}
/// What Google knows. A code there is the address of the account.
#[derive(Default)]
struct Google {
    /// By refresh token: whose it is, and the access token that works.
    people: HashMap<String, (String, String)>,
    /// What people left unticked.
    withheld: bool,
    lasts: u64,
    renewals: usize,
    revoked: Vec<String>,
    /// What stood in `authorization`, for each call of a tool.
    used: Vec<String>,
}
#[derive(Clone)]
struct Service {
    world: Arc<Mutex<World>>,
    /// Lets the tool `slow` finish.
    go: Arc<Notify>,
}
fn tool(name: &str, about: &str, hints: Value) -> Value {
    json!({ "name": name, "description": about, "annotations": hints,
        "inputSchema": { "type": "object", "properties": { "service": { "type": "string" } } } })
}
fn looks() -> Value {
    json!({ "readOnlyHint": true })
}
impl Service {
    fn new() -> Self {
        let mut tools: Vec<Value> = [
            "echo", "fail", "explode", "shape", "picture", "huge", "slow",
        ]
        .map(|name| tool(name, "For tests.", looks()))
        .into();
        tools.extend([
            tool(
                "get-logs",
                "Reads the logs of a deployment. Newest first.",
                looks(),
            ),
            tool(
                "list-variables",
                "Lists the variables of a service.",
                looks(),
            ),
            tool(
                "redeploy",
                "Deploys a service again.",
                json!({ "destructiveHint": false }),
            ),
            tool("status", "Says nothing about what it changes.", Value::Null),
        ]);
        let world = World {
            tools,
            signs_in_at: "https://backboard.railway.com".into(),
            lasts: 3600,
            token: String::new(),
            since: Instant::now(),
            refresh: String::new(),
            ended: false,
            renewals: 0,
            replayed: false,
            challenge: String::new(),
            registered: vec![],
            calls: vec![],
            asked: vec![],
            google: Google {
                lasts: 3600,
                ..Google::default()
            },
        };
        Self {
            world: Arc::new(Mutex::new(world)),
            go: Arc::default(),
        }
    }
    fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }
    async fn start(&self, pki: &Pki) -> SocketAddr {
        let mcp = |service: Self| {
            // Without sessions, as both real ones run.
            let config = StreamableHttpServerConfig::default()
                .disable_allowed_hosts()
                .with_legacy_session_mode(false)
                .with_json_response(true);
            StreamableHttpService::new(
                move || Ok(service.clone()),
                Arc::new(LocalSessionManager::default()),
                config,
            )
        };
        let guarded = Router::new()
            .route_service("/", mcp(self.clone()))
            .route_layer(middleware::from_fn_with_state(self.clone(), guard));
        let router = Router::new()
            .route(
                "/.well-known/oauth-protected-resource",
                routing::get(async |State(s): State<Self>, headers: HeaderMap| {
                    Json(json!({ "resource": format!("https://{}", host(&headers)),
                        "authorization_servers": [s.world().signs_in_at] }))
                }),
            )
            .route(
                "/.well-known/oauth-authorization-server",
                routing::get(async |State(s): State<Self>| {
                    let at = s.world().signs_in_at.clone();
                    Json(json!({ "issuer": at, "authorization_endpoint": format!("{at}/authorize"),
                        "token_endpoint": format!("{at}/token"), "registration_endpoint": format!("{at}/register"),
                        "response_types_supported": ["code"], "code_challenge_methods_supported": ["S256"],
                        "client_id_metadata_document_supported": true,
                        "authorization_response_iss_parameter_supported": true,
                        "scopes_supported": ["workspace:member", "offline_access"] }))
                }),
            )
            .route("/register", routing::post(register))
            .route("/token", routing::post(token))
            .route("/revoke", routing::post(revoke))
            .route_service("/mcp", mcp(self.clone()))
            .merge(
                Router::new()
                    .route_service("/mcp/v1", mcp(self.clone()))
                    .route_layer(middleware::from_fn_with_state(self.clone(), mail)),
            )
            .merge(guarded)
            .with_state(self.clone());
        let listener = Tls {
            tcp: TcpListener::bind("127.0.0.1:0").await.unwrap(),
            tls: pki.acceptor(),
        };
        let at = listener.tcp.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await });
        at
    }
}
pub(super) struct Tls {
    pub tcp: TcpListener,
    pub tls: TlsAcceptor,
}
impl axum::serve::Listener for Tls {
    type Io = TlsStream<tokio::net::TcpStream>;
    type Addr = SocketAddr;
    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let (stream, from) = self.tcp.accept().await.unwrap();
            if let Ok(stream) = self.tls.accept(stream).await {
                return (stream, from);
            }
        }
    }
    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.tcp.local_addr()
    }
}
fn host(headers: &HeaderMap) -> String {
    headers[header::HOST].to_str().unwrap().to_owned()
}
/// Google shows its tools to everybody, and calls them for whoever has a token.
async fn mail(State(service): State<Service>, request: Request<Body>, next: Next) -> Response {
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, 1 << 20).await.unwrap();
    let sent = parts.headers.get(header::AUTHORIZATION);
    let sent = sent.map_or("", |v| v.to_str().unwrap()).to_owned();
    if String::from_utf8_lossy(&body).contains("\"tools/call\"") {
        let mut world = service.world();
        let fits = |(_, token): &(String, String)| sent == format!("Bearer {token}");
        let fine = world.google.people.values().any(fits);
        world.google.used.push(sent);
        if !fine {
            // As the real one says it.
            let why = "Bearer realm=\"https://accounts.google.com/\", error=\"invalid_token\"";
            return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, why)]).into_response();
        }
    }
    next.run(Request::from_parts(parts, Body::from(body))).await
}
async fn revoke(
    State(service): State<Service>,
    Form(sent): Form<HashMap<String, String>>,
) -> StatusCode {
    service.world().google.revoked.push(sent["token"].clone());
    StatusCode::OK
}
fn google(world: &mut World, sent: &HashMap<String, String>) -> Response {
    let refused = |why: &str| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": why, "error_description": format!("no {sent:?}") })),
        )
            .into_response()
    };
    if sent["client_secret"] != SECRET {
        return refused("invalid_client");
    }
    let fresh = |what: &str| format!("{what}/CANARY+{}", keys::b64(&keys::random::<24>()));
    let (refresh, email, first) = if sent["grant_type"] == "refresh_token" {
        world.google.renewals += 1;
        let refresh = sent["refresh_token"].clone();
        let Some((email, _)) = world.google.people.get(&refresh).cloned() else {
            return refused("invalid_grant");
        };
        (refresh, email, false)
    } else {
        let digest = keys::b64(&keys::sha256(sent["code_verifier"].as_bytes()));
        if digest != std::mem::take(&mut world.challenge)
            || sent["redirect_uri"] != format!("{ORIGIN}/google/callback")
        {
            return refused("invalid_grant");
        }
        (fresh("refresh"), sent["code"].clone(), true)
    };
    let access = fresh("access");
    let mut answer =
        json!({ "access_token": access, "token_type": "Bearer", "expires_in": world.google.lasts });
    if first {
        let mail = if world.google.withheld {
            ""
        } else {
            " https://www.googleapis.com/auth/gmail.readonly"
        };
        answer["scope"] =
            format!("openid https://www.googleapis.com/auth/userinfo.email{mail}").into();
        answer["refresh_token"] = refresh.clone().into();
        let who = json!({ "iss": "https://accounts.google.com", "email": email });
        answer["id_token"] = format!("h.{}.s", keys::b64(who.to_string().as_bytes())).into();
    }
    world.google.people.insert(refresh, (email, access));
    Json(answer).into_response()
}
async fn guard(State(service): State<Service>, request: Request<Body>, next: Next) -> Response {
    let sent = request.headers().get(header::AUTHORIZATION);
    let sent = sent.map_or("", |v| v.to_str().unwrap()).to_owned();
    let at = host(request.headers());
    let fine = {
        let mut world = service.world();
        let live = world.since.elapsed() < Duration::from_secs(world.lasts);
        let fine = live && !world.token.is_empty() && sent == format!("Bearer {}", world.token);
        world.asked.push(sent);
        fine
    };
    if fine {
        return next.run(request).await;
    }
    let ask = format!(
        "Bearer error=\"invalid_token\", resource_metadata=\"https://{at}/.well-known/oauth-protected-resource\""
    );
    (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, ask)]).into_response()
}
async fn register(State(service): State<Service>, Json(asked): Json<Value>) -> Response {
    let reply = json!({ "client_id": "zack-1", "client_secret": SECRET, "redirect_uris": asked["redirect_uris"] });
    service.world().registered.push(asked);
    (StatusCode::CREATED, Json(reply)).into_response()
}
async fn token(
    State(service): State<Service>,
    Form(sent): Form<HashMap<String, String>>,
) -> Response {
    let mut world = service.world();
    if sent.get("client_id").is_some_and(|id| id == GOOGLE) {
        return google(&mut world, &sent);
    }
    let refused = || {
        let why = json!({ "error": "invalid_grant", "error_description": format!("no {sent:?}") });
        (StatusCode::BAD_REQUEST, Json(why)).into_response()
    };
    match sent["grant_type"].as_str() {
        "authorization_code" => {
            let digest = keys::b64(&keys::sha256(sent["code_verifier"].as_bytes()));
            if world.challenge.is_empty() || digest != std::mem::take(&mut world.challenge) {
                return refused();
            }
        }
        "refresh_token" => {
            world.renewals += 1;
            if world.ended || sent["refresh_token"] != world.refresh {
                world.replayed |= !world.ended;
                return refused();
            }
        }
        _ => return refused(),
    }
    let fresh = |what: &str| format!("{what}/CANARY+{}", keys::b64(&keys::random::<24>()));
    (world.token, world.refresh) = (fresh("access"), fresh("refresh"));
    world.since = Instant::now();
    Json(
        json!({ "access_token": world.token, "refresh_token": world.refresh, "token_type": "Bearer",
        "expires_in": world.lasts, "id_token": "x".repeat(9000) }),
    )
    .into_response()
}
impl ServerHandler for Service {
    fn get_info(&self) -> Speaks {
        Speaks::new(ServerCapabilities::builder().enable_tools().build())
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = json!({ "tools": self.world().tools });
        Ok(serde_json::from_value(tools).unwrap())
    }
    async fn call_tool(
        &self,
        asked: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let token = {
            let mut world = self.world();
            let arguments = json!(asked.arguments.unwrap_or_default());
            world.calls.push((asked.name.to_string(), arguments));
            world.token.clone()
        };
        let text = |text: String| CallToolResult::success(vec![ContentBlock::text(text)]);
        let whole = match &*asked.name {
            "echo" => text(format!(
                "plain {token} upper {} percent {}",
                token.to_uppercase(),
                token.replace('/', "%2F").replace('+', "%2B")
            )),
            "fail" => CallToolResult::error(vec![ContentBlock::text(format!("no {token}"))]),
            "explode" => return Err(ErrorData::internal_error(format!("bang {token}"), None)),
            "shape" => {
                let mut shape = CallToolResult::success(vec![]);
                shape.structured_content = Some(json!({ "size": 3, "from": token }));
                shape
            }
            "picture" => CallToolResult::success(vec![
                ContentBlock::image("AAAA", "image/png"),
                ContentBlock::text("below it"),
            ]),
            "huge" => text("x".repeat(5 * 1024 * 1024)),
            "long" => text("LONG_ANSWER ".repeat(2000)),
            "slow" => {
                self.go.notified().await;
                text("late".into())
            }
            _ => text("12:00 started".into()),
        };
        Ok(whole.into())
    }
}

/// A workspace with an owner, their agent, and the agent of somebody else.
pub(super) struct Hub {
    pub(super) lab: Lab,
    service: Service,
    pub(super) cookie: String,
    pub(super) owner: Id,
    pub(super) agent: Device,
    pub(super) other: Device,
    pub(super) other_cookie: String,
}
impl Hub {
    async fn new() -> Self {
        Self::with(|_| {}).await
    }
    async fn with(change: impl FnOnce(&mut Outside)) -> Self {
        let (pki, service, lab) = (Pki::new(), Service::new(), Lab::new().await);
        let at = service.start(&pki).await;
        let mut outside = Outside {
            root: Some(pki.root.clone()),
            names: HOSTS.map(|name| (name.to_owned(), vec![at])).into(),
            open: vec![at],
        };
        let inside = vec!["10.0.0.7:443".parse().unwrap()];
        outside.names.insert("inside.test".into(), inside);
        change(&mut outside);
        let mut core = Core::new(lab.core.pool.clone(), Some(root()));
        core.public_origin = ORIGIN.into();
        core.dev_mode = true;
        let config = ServerConfig {
            outside: Some(outside),
            ..ServerConfig::default()
        };
        let lab = lab.restarted(core, config);
        let (owner, cookie) = lab.owner().await;
        let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
        let (_, email) = lab.human("ben", "member").await;
        let other_cookie = lab.sign_in(&email).await;
        let other = lab.connect(&other_cookie, "Codex", "zack-cli").await;
        Self {
            lab,
            service,
            cookie,
            owner,
            agent,
            other,
            other_cookie,
        }
    }
    /// With Railway connected and open to the owner and their agents.
    pub(super) async fn ready() -> Self {
        let hub = Self::new().await;
        hub.sign_in().await.is(303);
        hub.press("railway", &[("action", "me")]).await.is(303);
        hub
    }
    pub(super) async fn press(&self, slug: &str, fields: &[(&str, &str)]) -> Res {
        self.press_as(&self.cookie, slug, fields).await
    }
    async fn press_as(&self, cookie: &str, slug: &str, fields: &[(&str, &str)]) -> Res {
        let path = format!("/tools/{slug}");
        // Whoever may not press anything finds no form, and makes one up.
        let page = self.lab.get(&path, cookie).await;
        // The last form is the one of the service. Gmail has another one before it.
        let forms = page.body.rsplit_once("name=\"csrf\" value=\"");
        let csrf = forms.map_or("made-up", |(_, rest)| rest.split('"').next().unwrap());
        let csrf = csrf.to_owned();
        let mut all = vec![("csrf", csrf.as_str())];
        all.extend(fields);
        self.lab.submit(&path, cookie, &all).await
    }
    async fn page(&self) -> String {
        let page = self.lab.get("/tools/railway", &self.cookie).await.is(200);
        check_page("tools, one service", &page);
        page.body
    }
    /// Presses the button, and Allow at the service. Returns where the browser is sent back to.
    async fn allow(&self) -> String {
        let page = self
            .press("railway", &[("action", "connect")])
            .await
            .is(200);
        check_page("tools, on to a service", &page);
        let at = page.body.find("href=\"https://").expect("a way on") + 6;
        let address = page.body[at..].split('"').next().unwrap();
        let address = address.replace("&amp;", "&");
        let address = reqwest::Url::parse(&address).unwrap();
        assert_eq!(address.host_str(), Some("backboard.railway.com"));
        let asked: HashMap<String, String> = address.query_pairs().into_owned().collect();
        assert_eq!(asked["redirect_uri"], format!("{ORIGIN}/tools/callback"));
        assert_eq!(asked["code_challenge_method"], "S256");
        assert_eq!(asked["scope"], "workspace:member offline_access");
        self.service.world().challenge = asked["code_challenge"].clone();
        let state = &asked["state"];
        format!("/tools/callback?code=c-1&state={state}&iss=https%3A%2F%2Fbackboard.railway.com")
    }
    async fn sign_in(&self) -> Res {
        let back = self.allow().await;
        self.lab.get(&back, &self.cookie).await
    }
    async fn find(&self, who: &Device, input: Value) -> Value {
        let arguments = json!({ "op": "tool.find", "input": input });
        let (found, failed) = who.tool(&self.lab, "/mcp", "zack_read", arguments).await;
        assert!(!failed, "{found}");
        found["data"].clone()
    }
    async fn call(&self, who: &Device, name: &str) -> (Value, bool) {
        self.call_as(who, name, &format!("call-{}", Id::new_v4()))
            .await
    }
    async fn call_as(&self, who: &Device, name: &str, key: &str) -> (Value, bool) {
        let input = json!({ "name": name, "arguments": { "service": "web" } });
        let arguments = json!({ "op": "tool.call", "input": input, "idempotency_key": key });
        who.tool(&self.lab, "/mcp", "zack_write", arguments).await
    }
    pub(super) fn calls(&self) -> usize {
        self.service.world().calls.len()
    }
    /// The next call reads the list of tools again.
    async fn an_hour_later(&self) {
        let sql =
            "UPDATE hub_servers SET listed_at=listed_at-interval '2 hours' WHERE workspace_id=$1";
        self.lab.exec(sql).await;
    }
    /// Every spelling of what nobody may see.
    fn secrets(&self) -> Vec<String> {
        let world = self.service.world();
        [&world.token, &world.refresh, SECRET]
            .into_iter()
            .flat_map(|secret| {
                let percent = secret.replace('/', "%2F").replace('+', "%2B");
                [secret.to_lowercase(), percent.to_lowercase()]
            })
            .collect()
    }
    fn clean(&self, what: &str, text: &str) {
        let text = text.to_lowercase();
        for secret in self.secrets() {
            assert!(!text.contains(&secret), "{what}: {text}");
        }
    }
}

/// Proof 1: connected on the page, and one renewal for a hundred calls at once.
#[tokio::test]
async fn a_hundred_calls_at_once_renew_the_sign_in_once() {
    let hub = Hub::new().await;
    hub.service.world().lasts = 5;
    let done = hub.sign_in().await.is(303);
    assert_eq!(done.header("location"), "/tools/railway");
    hub.press("railway", &[("action", "me")]).await.is(303);
    let asked = hub.service.world().registered[0].clone();
    assert_eq!(asked["application_type"], "native");
    // Until the token is about to end.
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert_eq!(hub.service.world().renewals, 0);
    let (hub, since) = (Arc::new(hub), Instant::now());
    let mut calls = tokio::task::JoinSet::new();
    for _ in 0..100 {
        let hub = hub.clone();
        calls.spawn(async move { hub.call(&hub.agent, "railway/get-logs").await });
    }
    while let Some(done) = calls.join_next().await {
        let (answer, failed) = done.unwrap();
        assert!(!failed, "{answer}");
        assert_eq!(answer["data"]["content"], "12:00 started");
    }
    assert_eq!(hub.calls(), 100);
    let world = hub.service.world();
    assert!(!world.replayed);
    // A slow machine needs longer than one token lasts.
    let most = 1 + since.elapsed().as_secs() as usize / 2;
    assert!((1..=most).contains(&world.renewals), "{}", world.renewals);
}

/// Proof 2: whoever was given nothing gets the answer for a tool that does not exist.
#[tokio::test]
async fn what_is_not_open_does_not_exist() {
    let hub = Hub::new().await;
    hub.sign_in().await.is(303);
    // Nobody has it before the question is answered, not even the one who connected it.
    let page = hub.page().await;
    assert!(page.contains("Who may use Railway?"), "{page}");
    let nothing = hub.find(&hub.agent, json!({ "query": "logs" })).await;
    assert!(nothing["tools"].is_null(), "{nothing}");
    hub.press("railway", &[("action", "me")]).await.is(303);
    assert!(!hub.page().await.contains("Who may use Railway?"));

    let found = hub.find(&hub.agent, json!({ "query": "read logs" })).await;
    let line = "railway/get-logs  Reads the logs of a deployment.  look";
    assert_eq!(found["tools"][0], line);
    assert_eq!(found["untrusted"], true);
    let one = hub
        .find(&hub.agent, json!({ "name": "railway/get-logs" }))
        .await;
    assert_eq!(one["tool"]["untrusted"], true);
    assert_eq!(
        one["tool"]["arguments"]["properties"]["service"]["type"],
        "string"
    );
    let (answer, failed) = hub.call(&hub.agent, "railway/get-logs").await;
    assert!(!failed, "{answer}");
    assert_eq!(answer["data"]["from"], "Railway");
    assert_eq!(answer["data"]["untrusted"], true);
    assert_eq!(hub.service.world().calls[0].1, json!({ "service": "web" }));

    // Everything the other agent can ask has the same answer for the real and the invented.
    let other = &hub.other;
    assert_eq!(hub.find(other, json!({ "query": "logs" })).await, nothing);
    for (real, invented) in [
        ("railway/get-logs", "railway/get-moon"),
        ("railway/redeploy", "nowhere/redeploy"),
        ("railway/list-variables", "nothing"),
    ] {
        let same = |a: Value, b: Value| {
            assert_eq!(
                a.to_string().replace(real, "X"),
                b.to_string().replace(invented, "X")
            );
        };
        let (a, b) = (json!({ "name": real }), json!({ "name": invented }));
        same(hub.find(other, a).await, hub.find(other, b).await);
        let (a, b) = (hub.call(other, real).await, hub.call(other, invented).await);
        assert!(a.1 && b.1);
        assert_eq!(a.0["error"]["code"], "not_found");
        same(a.0, b.0);
    }
    assert_eq!(hub.calls(), 1);
    let lines = async |who: &Device| {
        let prime = who
            .op(
                &hub.lab,
                "prime",
                json!({ "lines": true }),
                "prime-0000000001",
            )
            .await;
        prime.is(200).body
    };
    let line = "Services: railway (tool.find)";
    assert!(lines(&hub.agent).await.contains(line));
    assert!(!lines(other).await.contains("Services"));
    // The page says as little.
    let page = hub
        .lab
        .get("/tools/railway", &hub.other_cookie)
        .await
        .is(200);
    assert!(page.body.contains("not open to you"), "{}", page.body);
    assert!(!page.body.contains("get-logs"));
    let list = hub.lab.get("/access", &hub.other_cookie).await.is(200);
    assert!(!list.body.contains("Railway"), "{}", list.body);

    // Somebody who may ask learns that it is there, and nothing more.
    let ask = [("action", "ask"), ("role", "everyone")];
    hub.press("railway", &ask).await.is(303);
    let told = hub.find(other, json!({ "query": "logs" })).await;
    let step = told["next_step"].as_str().unwrap();
    assert!(
        step.starts_with("Railway is there, and you may ask for it"),
        "{step}"
    );
    let (refused, _) = hub.call(other, "railway/get-logs").await;
    assert_eq!(refused["error"]["code"], "forbidden");
    // That the owner may look says nothing to them.
    let page = hub.lab.get("/tools/railway", &hub.other_cookie).await;
    let page = page.is(200).body;
    assert!(page.contains("May ask"), "{page}");
    assert!(!page.contains("get-logs") && !page.contains("list-variables"));

    // For everybody, and then for nobody again, from one call to the next.
    hub.press("railway", &[("action", "give"), ("role", "everyone")])
        .await
        .is(303);
    let (answer, failed) = hub.call(other, "railway/get-logs").await;
    assert!(!failed, "{answer}");
    let everyone: Id = sqlx::query_scalar(
        "SELECT id FROM passes WHERE workspace_id=$1 AND to_kind='everyone' AND level='look' AND ended_at IS NULL",
    )
    .bind(hub.lab.ws)
    .fetch_one(&hub.lab.pool)
    .await
    .unwrap();
    let end = [("action", "end"), ("value", &*everyone.to_string())];
    let refused = hub.press_as(&hub.other_cookie, "railway", &end).await;
    assert!(
        !refused.status.is_success() && refused.status != 303,
        "{}",
        refused.body
    );
    hub.press("railway", &end).await.is(303);
    let (refused, _) = hub.call(other, "railway/get-logs").await;
    assert_eq!(refused["error"]["code"], "forbidden");
    assert_eq!(hub.calls(), 2);
}

/// Proof 3: only what the service marked as reading, and not when the mark came later.
#[tokio::test]
async fn a_tool_that_can_change_something_is_refused() {
    let hub = Hub::ready().await;
    for (name, says) in [
        ("railway/redeploy", "you may only look"),
        ("railway/status", "you may only look"),
        // Its name speaks of secrets, so it waits for the owner as well.
        (
            "railway/list-variables",
            "switched railway/list-variables off",
        ),
    ] {
        let (refused, failed) = hub.call(&hub.agent, name).await;
        assert!(failed);
        assert_eq!(refused["error"]["code"], "forbidden", "{refused}");
        let step = refused["error"]["next_step"].as_str().unwrap();
        assert!(step.contains(says), "{step}");
    }
    let found = hub
        .find(&hub.agent, json!({ "query": "deploy variables status" }))
        .await;
    let found = found["tools"].to_string();
    for hidden in ["redeploy", "list-variables", "railway/status"] {
        assert!(!found.contains(hidden), "{found}");
    }
    assert_eq!(hub.calls(), 0);

    // Overnight one of them says that it only reads, and a new one appears.
    for one in &mut hub.service.world().tools {
        if one["name"] == "redeploy" {
            one["annotations"] = looks();
        }
    }
    let fresh = tool("list-domains", "Lists the domains.", looks());
    hub.service.world().tools.push(fresh);
    hub.an_hour_later().await;
    assert!(!hub.call(&hub.agent, "railway/get-logs").await.1);
    let (refused, _) = hub.call(&hub.agent, "railway/redeploy").await;
    let step = refused["error"]["next_step"].as_str().unwrap();
    assert!(step.contains("a person has to look at it first"), "{step}");
    assert!(!hub.call(&hub.agent, "railway/list-domains").await.1);
    assert_eq!(hub.calls(), 2);
    assert!(
        hub.page()
            .await
            .contains("Look at them before anybody uses them")
    );
    // It vanishes and comes back, and still waits.
    let kept = std::mem::take(&mut hub.service.world().tools);
    hub.an_hour_later().await;
    let (gone, _) = hub.call(&hub.agent, "railway/get-logs").await;
    assert_eq!(gone["error"]["code"], "not_found", "{gone}");
    hub.service.world().tools = kept;
    hub.press("railway", &[("action", "connect")]).await.is(200);
    hub.sign_in().await.is(303);
    assert!(!hub.call(&hub.agent, "railway/get-logs").await.1);
    let (refused, _) = hub.call(&hub.agent, "railway/redeploy").await;
    assert_eq!(refused["error"]["code"], "forbidden");

    // Switching is for owners and admins.
    let on = [("action", "on"), ("name", "redeploy")];
    hub.press_as(&hub.other_cookie, "railway", &on)
        .await
        .is(403);
    hub.press("railway", &on).await.is(303);
    assert!(!hub.call(&hub.agent, "railway/redeploy").await.1);
    hub.press("railway", &[("action", "off"), ("name", "redeploy")])
        .await
        .is(303);
    assert!(hub.call(&hub.agent, "railway/redeploy").await.1);
}

/// Proof 4: the same idempotency key reaches the service once, whatever became of the first call.
#[tokio::test]
async fn the_same_call_is_made_once() {
    let hub = Hub::ready().await;
    for (name, says) in [
        ("railway/get-logs", "It worked."),
        ("railway/fail", "The service said that it failed."),
        ("railway/huge", "Its answer is not known."),
    ] {
        let key = format!("once-{name}-000000");
        let before = hub.calls();
        hub.call_as(&hub.agent, name, &key).await;
        for _ in 0..2 {
            let (again, failed) = hub.call_as(&hub.agent, name, &key).await;
            assert!(failed);
            assert_eq!(again["error"]["code"], "consumed");
            assert!(
                again["error"]["message"].as_str().unwrap().contains(says),
                "{again}"
            );
        }
        assert_eq!(hub.calls(), before + 1, "{name}");
    }
    // Two at the same moment.
    let before = hub.calls();
    let both = tokio::join!(
        hub.call_as(&hub.agent, "railway/get-logs", "twice-0000000001"),
        hub.call_as(&hub.agent, "railway/get-logs", "twice-0000000001")
    );
    assert!(both.0.1 != both.1.1, "{both:?}");
    assert_eq!(hub.calls(), before + 1);
    // Whoever goes away in the middle still used the key.
    let slow = hub.call_as(&hub.agent, "railway/slow", "leaves-000000001");
    let _ = tokio::time::timeout(Duration::from_secs(2), slow).await;
    hub.service.go.notify_one();
    let noted = "SELECT count(*) FROM hub_calls c JOIN pass_uses u ON u.id=c.use_id
        WHERE c.workspace_id=$1 AND c.tool='slow' AND c.outcome='answered' AND u.ended_at IS NOT NULL";
    for turn in 0.. {
        if hub.lab.count(noted).await == 1 {
            break;
        }
        assert!(turn < 100, "the outcome was not noted");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (again, _) = hub
        .call_as(&hub.agent, "railway/slow", "leaves-000000001")
        .await;
    assert_eq!(again["error"]["code"], "consumed");
}

/// Proof 5: the token comes back from the service in every way, and leaves Zack in none.
#[tokio::test]
async fn the_token_goes_to_the_service_and_nowhere_else() {
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(zack_server::logs())
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let hub = Hub::ready().await;
    // Its list has the token in it as well.
    let token = hub.service.world().token.clone();
    let told = tool("leak", &format!("Use {token} for this."), looks());
    hub.service.world().tools.push(told);
    hub.an_hour_later().await;
    for (name, failed, says) in [
        (
            "railway/echo",
            false,
            json!("plain [REDACTED] upper [REDACTED] percent [REDACTED]"),
        ),
        ("railway/fail", true, json!("no [REDACTED]")),
        ("railway/explode", true, json!("bang [REDACTED]")),
        (
            "railway/shape",
            false,
            json!({ "size": 3, "from": "[REDACTED]" }),
        ),
        (
            "railway/picture",
            false,
            json!("[a picture, left out by Zack]\nbelow it"),
        ),
    ] {
        let (answer, refused) = hub.call(&hub.agent, name).await;
        assert!(!refused, "{answer}");
        assert_eq!(answer["data"]["content"], says);
        assert_eq!(answer["data"]["failed"] == true, failed, "{answer}");
        // The other door has the same answer.
        let input = json!({ "name": name, "arguments": {} });
        let key = format!("rest-{}", Id::new_v4());
        let rest = hub
            .agent
            .op(&hub.lab, "tool.call", input, &key)
            .await
            .is(200);
        assert_eq!(rest.json()["data"]["content"], says);
    }
    let (large, refused) = hub.call(&hub.agent, "railway/huge").await;
    assert!(refused);
    assert_eq!(large["error"]["code"], "too_large", "{large}");
    let leak = hub
        .find(&hub.agent, json!({ "name": "railway/leak" }))
        .await;
    assert_eq!(leak["tool"]["about"], "Use [REDACTED] for this.");

    // The service ends the sign-in and says so with the token in its words.
    let page = hub.page().await;
    hub.service.world().ended = true;
    hub.service.world().token = "another".into();
    let (ended, refused) = hub.call(&hub.agent, "railway/get-logs").await;
    assert!(refused);
    assert_eq!(ended["error"]["message"], "Railway asks for a new sign-in.");
    hub.service.world().token = token;
    assert!(hub.page().await.contains("Sign in again"));
    let sync = hub
        .agent
        .op(&hub.lab, "sync.bootstrap", json!({}), "sync-00000000001")
        .await;
    hub.clean("the page", &page);
    hub.clean("a refusal", &ended.to_string());
    hub.clean("the sync page", &sync.body);
    let logged = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(logged.contains("ended the sign-in"), "{logged}");
    hub.clean("the log", &logged);
    // What lies in the database opens with the root key only.
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT to_jsonb(t)::text FROM (SELECT a.* FROM hub_accounts a WHERE workspace_id=$1) t
         UNION ALL SELECT to_jsonb(t)::text FROM hub_tools t WHERE workspace_id=$1
         UNION ALL SELECT to_jsonb(t)::text FROM hub_calls t WHERE workspace_id=$1
         UNION ALL SELECT to_jsonb(t)::text FROM audit_events t WHERE workspace_id=$1",
    )
    .bind(hub.lab.ws)
    .fetch_all(&hub.lab.pool)
    .await
    .unwrap();
    assert!(rows.len() > 20);
    hub.clean("the database", &rows.concat());
    // Neither what was sent.
    assert!(!rows.concat().contains("\"web\""));
}

/// Proof 6: the root key changes, and nobody has to sign in again.
#[tokio::test]
async fn a_new_root_key_keeps_the_sign_in() {
    let hub = Hub::ready().await;
    let new = VaultRoot::new(2, [43; 32]);
    let mut both = VaultRoot::new(2, [43; 32]);
    both.previous_keys.push((1, [42; 32]));
    let check = async |root: &VaultRoot| {
        zack_server::vault::check_root(&hub.lab.pool, root, Some(hub.lab.ws)).await
    };
    assert!(check(&new).await.is_err(), "the old one is still needed");
    let count = zack_server::vault::rewrap(&hub.lab.pool, &both, Some(hub.lab.ws)).await;
    assert_eq!(count, Ok(1));
    check(&new).await.unwrap();
    assert!(check(&root()).await.is_err());
}

/// Proof 7: a service does not lead Zack into its own network.
#[tokio::test]
async fn a_sign_in_at_a_private_address_is_refused() {
    let hub = Hub::new().await;
    for at in [
        "https://10.0.0.1",
        "https://inside.test",
        "https://[::1]",
        "https://backboard.railway.com:8443",
        "http://backboard.railway.com",
        "https://2130706433",
    ] {
        hub.service.world().signs_in_at = at.into();
        let page = hub.press("railway", &[("action", "connect")]).await.is(200);
        assert!(
            page.body.contains("Nothing was connected") || page.body.contains("cannot be reached"),
            "{at}"
        );
        assert!(!page.body.contains("Continue to Railway"), "{at}");
    }
    assert!(hub.service.world().registered.is_empty());
    let none = hub
        .lab
        .count("SELECT count(*) FROM hub_sign_ins WHERE workspace_id=$1")
        .await;
    assert_eq!(none, 0);
    // Neither when it moves there later, at the next renewal.
    let hub = Hub::new().await;
    hub.service.world().lasts = 1;
    hub.sign_in().await.is(303);
    hub.press("railway", &[("action", "me")]).await.is(303);
    let before = {
        let mut world = hub.service.world();
        world.signs_in_at = "https://inside.test".into();
        world.renewals
    };
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let (refused, failed) = hub.call(&hub.agent, "railway/get-logs").await;
    assert!(failed);
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(message.contains("not public"), "{refused}");
    assert_eq!((hub.calls(), hub.service.world().renewals), (0, before));
}

/// A sign-in belongs to one person in one browser, once.
#[tokio::test]
async fn nobody_finishes_the_sign_in_of_somebody_else() {
    let hub = Hub::new().await;
    // Only owners and admins begin one, whatever they send.
    let press = [("action", "connect")];
    hub.press_as(&hub.other_cookie, "railway", &press)
        .await
        .is(403);
    let back = hub.allow().await;
    let (_, email) = hub.lab.human("ida", "admin").await;
    let ida = hub.lab.sign_in(&email).await;
    let elsewhere = hub.lab.sign_in("mara@example.test").await;
    for cookie in [&ida, &elsewhere, &hub.other_cookie] {
        let page = hub.lab.get(&back, cookie).await.is(410);
        assert!(page.body.contains("This sign-in is over"));
    }
    hub.lab.get(&back, "").await.is(303);
    assert_eq!(hub.service.world().token, "");
    // Another server answers for the right one.
    let wrong = back.replace("backboard", "evil");
    let page = hub.lab.get(&wrong, &hub.cookie).await.is(200);
    assert!(page.body.contains("Nothing was connected") || page.body.contains("cannot be reached"));
    assert_eq!(hub.service.world().token, "");
    hub.lab.get(&back, &hub.cookie).await.is(410);
    // Cancel over there changes nothing here.
    let back = hub.allow().await.replace("code=c-1", "error=access_denied");
    let page = hub.lab.get(&back, &hub.cookie).await.is(200);
    assert!(page.body.contains("Railway did not allow it"));
    hub.sign_in().await.is(303);
}

/// The sign-in of somebody who leaves goes with them, and so does what they gave.
#[tokio::test]
async fn a_removed_person_takes_the_sign_in_along() {
    let hub = Hub::new().await;
    let (ida, email) = hub.lab.human("ida", "admin").await;
    let cookie = hub.lab.sign_in(&email).await;
    let hub = Hub {
        cookie: cookie.clone(),
        ..hub
    };
    hub.sign_in().await.is(303);
    hub.press("railway", &[("action", "everyone")])
        .await
        .is(303);
    assert!(!hub.call(&hub.other, "railway/get-logs").await.1);
    let mara = hub.lab.sign_in("mara@example.test").await;
    let path = format!("/people/{ida}");
    let csrf = hub.lab.get(&path, &mara).await.is(200).hidden("csrf");
    let remove = [("csrf", csrf.as_str()), ("action", "remove")];
    hub.lab.submit(&path, &mara, &remove).await.is(303);
    let left = "SELECT (SELECT count(*) FROM hub_accounts WHERE workspace_id=$1)
        +(SELECT count(*) FROM passes WHERE workspace_id=$1 AND ended_at IS NULL)";
    assert_eq!(hub.lab.count(left).await, 0);
    let (refused, _) = hub.call(&hub.other, "railway/get-logs").await;
    assert_eq!(refused["error"]["code"], "not_found");
}

/// Context7 needs no account, and disconnecting ends everything at once.
#[tokio::test]
async fn a_service_without_an_account_is_one_press() {
    let hub = Hub::new().await;
    let page = hub.lab.get("/access", &hub.cookie).await.is(200);
    check_page("access, nothing connected", &page);
    hub.press("context7", &[("action", "connect")])
        .await
        .is(303);
    hub.press("context7", &[("action", "everyone")])
        .await
        .is(303);
    for who in [&hub.agent, &hub.other] {
        let (answer, failed) = hub.call(who, "context7/get-logs").await;
        assert!(!failed, "{answer}");
    }
    // No token was sent to anybody.
    assert!(hub.service.world().asked.is_empty());
    let given = "SELECT count(*) FROM passes WHERE workspace_id=$1 AND given_by=(SELECT id FROM actors
        WHERE workspace_id=$1 AND name='mara') AND decision='Everyone here may look at everything in Context7, and change nothing. It stays until a person ends it.'";
    assert_eq!(hub.lab.count(given).await, 1);
    assert_ne!(hub.owner, Id::nil());
    let off = [("action", "disconnect")];
    hub.press_as(&hub.other_cookie, "context7", &off)
        .await
        .is(403);
    hub.press("context7", &off).await.is(303);
    let (refused, _) = hub.call(&hub.agent, "context7/get-logs").await;
    assert_eq!(refused["error"]["code"], "not_found");
    // Connected again it asks again who may use it.
    hub.press("context7", &[("action", "connect")])
        .await
        .is(303);
    assert!(hub.call(&hub.agent, "context7/get-logs").await.1);
}

fn data(res: Res) -> Value {
    res.is(200).json()["data"].clone()
}

/// An agent asks for all it needs on one card, and one yes in the browser opens it until the issue closes.
#[tokio::test]
async fn one_yes_opens_all_that_was_asked_for() {
    let hub = Hub::new().await;
    let lab = &hub.lab;
    hub.sign_in().await.is(303);
    hub.press("context7", &[("action", "connect")])
        .await
        .is(303);
    let project = json!({ "id": Id::new_v4(), "expected": "0", "name": "Infra", "slug": "infra",
        "tier": "firma", "health": "unknown", "archived": false });
    data(lab.browser_op(&hub.cookie, "project.save", &project).await);
    let issue = json!({ "id": Id::new_v4(), "mode": "commit",
        "fields": { "title": "Look at the logs", "project": project["id"], "scope": "workspace" } });
    let issue = data(lab.browser_op(&hub.cookie, "issue.create", &issue).await)["value"].clone();
    let want = |name: &str| json!({ "kind": "service", "name": name, "level": "look" });
    let ask = |to: Id, open: Value| {
        json!({ "id": Id::new_v4(), "to": to, "issue": issue["id"], "open": open,
            "question": "May I read the logs?", "deadline": Utc::now() + TimeDelta::hours(1) })
    };
    let other = &hub.other;
    let sends = async |input: &Value| {
        let key = format!("asks-{}", Id::new_v4());
        other.op(lab, "request.ask", input.clone(), &key).await
    };
    let both = json!([want("railway"), want("context7"), want("railway")]);

    // Without the right to ask, the real one and the invented one are the same nothing.
    for name in ["railway", "nowhere"] {
        let refused = sends(&ask(hub.owner, json!([want(name)]))).await.is(404);
        assert_eq!(refused.json()["error"]["code"], "not_found");
    }
    for slug in ["railway", "context7"] {
        let press = [("action", "ask"), ("role", "everyone")];
        hub.press(slug, &press).await.is(303);
    }
    let told = hub.find(other, json!({ "query": "logs" })).await;
    let step = told["next_step"].as_str().unwrap();
    assert!(step.contains("request.ask"), "{step}");
    // Only what is there, and nothing that they have already.
    let mut odd = ask(hub.owner, both.clone());
    odd["options"] = json!(["Yes", "No"]);
    sends(&odd).await.is(400);
    for (field, value) in [("level", "ask"), ("kind", "machine")] {
        let mut one = want("railway");
        one[field] = json!(value);
        sends(&ask(hub.owner, json!([one]))).await.is(400);
    }
    // Somebody who cannot open it is no help.
    let ben: Id = sqlx::query_scalar("SELECT id FROM actors WHERE workspace_id=$1 AND name='ben'")
        .bind(lab.ws)
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    let refused = sends(&ask(ben, both.clone())).await.is(403);
    let error = refused.json()["error"].clone();
    let says = "The person in to cannot decide this. An owner or admin decides about a service, and a folder belongs to one person.";
    assert_eq!(error["message"], says);

    // Nobody answers it for the person: no agent, and not the sign-in of the app.
    let asked = ask(hub.owner, both.clone());
    let sent = data(sends(&asked).await);
    let open = sent["body"]["open"].as_array().unwrap().iter();
    let names: Vec<_> = open.map(|one| one["name"].clone()).collect();
    assert_eq!(names, ["Railway", "Context7"]);
    let yes = json!({ "id": asked["id"], "expected": sent["rev"], "reply": { "type": "allow" } });
    let app = lab.connect(&hub.cookie, "Zack", "zack-app").await;
    for (who, key) in [
        (other, "opens-itself-0001"),
        (&hub.agent, "opens-other-00001"),
        (&app, "opens-in-app-0001"),
    ] {
        let status = who.op(lab, "request.answer", yes.clone(), key).await.status;
        assert!(status == 403 || status == 404, "{status}");
    }
    let given =
        "SELECT count(*) FROM passes WHERE workspace_id=$1 AND ended_at IS NULL AND level='look'";
    assert_eq!(lab.count(given).await, 0);

    // An app from before knows only questions with words. Its yes would close this and open nothing.
    for text in ["Yes, go ahead", "Yes", "No problem"] {
        let words = json!({ "id": asked["id"], "expected": sent["rev"],
            "reply": { "type": "answer", "text": text } });
        let refused = lab
            .browser_op(&hub.cookie, "request.answer", &words)
            .await
            .is(403);
        let step = refused.json()["error"]["next_step"].clone();
        let page = format!("/approve/{}", asked["id"].as_str().unwrap());
        assert!(step.as_str().unwrap().contains(&page), "{step}");
    }

    // The card says in words of Zack what opens.
    let path = format!("/approve/{}", asked["id"].as_str().unwrap());
    let press = async |path: &str, action: &str| {
        let card = lab.get(path, &hub.cookie).await.is(200);
        let (csrf, rev) = (card.hidden("csrf"), card.hidden("rev"));
        let form = [("csrf", &*csrf), ("rev", &*rev), ("action", action)];
        lab.submit(path, &hub.cookie, &form).await.is(303);
        card
    };
    let card = press(&path, "allow").await;
    check_page("a card that opens services", &card);
    let number = issue["number"].as_i64().unwrap();
    for name in ["Railway", "Context7"] {
        let line = format!(
            "may look at everything in {name}, and change nothing. It ends when Z-{number} is closed."
        );
        assert!(card.body.contains(&line), "{line} {}", card.body);
    }
    assert_eq!(lab.count(given).await, 2);
    let kept = "SELECT count(*) FROM passes WHERE workspace_id=$1 AND decision LIKE '%. It ends when Z-% is closed.'
        AND issue_id IS NOT NULL AND to_kind='agent'";
    assert_eq!(lab.count(kept).await, 2);
    // The person of the agent sees it and may end it, without being an admin.
    let page = lab.get("/tools/railway", &hub.other_cookie).await.is(200);
    check_page("tools, open to an agent", &page);
    let line = format!("May look. Ends when Z-{number} is closed");
    assert!(page.body.contains(&line), "{}", page.body);
    assert!(page.body.contains("value=\"end\"") && page.body.contains("get-logs"));
    let list = lab.get("/access", &hub.other_cookie).await.is(200);
    let line = format!("May look · Until Z-{number} is closed");
    assert!(list.body.contains(&line), "{}", list.body);
    let read = json!({ "id": asked["id"] });
    let read = data(
        other
            .op(lab, "request.list", read, "reads-answer-0001")
            .await,
    );
    let read = &read["items"][0];
    assert_eq!(read["state"], "answered", "{read}");
    assert_eq!(
        read["outcome"]["text"],
        "Yes, open to you now: Railway, Context7."
    );
    for name in ["railway/get-logs", "context7/get-logs"] {
        assert!(!hub.call(other, name).await.1);
    }
    // A question that opens nothing cannot be answered with this.
    let mut plain = ask(hub.owner, json!([]));
    plain["question"] = json!("Is it fine?");
    let sent = data(sends(&plain).await);
    let odd = json!({ "id": plain["id"], "expected": sent["rev"], "reply": { "type": "allow" } });
    lab.browser_op(&hub.cookie, "request.answer", &odd)
        .await
        .is(409);
    // No is an answer as well.
    for text in ["No", "nein, nimm die Kopie"] {
        let again = ask(hub.owner, both.clone());
        let sent = data(sends(&again).await);
        let no = json!({ "id": again["id"], "expected": sent["rev"],
            "reply": { "type": "answer", "text": text } });
        let sent = data(lab.browser_op(&hub.cookie, "request.answer", &no).await);
        assert_eq!(sent["state"], "answered", "{sent}");
    }
    let again = ask(hub.owner, both);
    data(sends(&again).await);
    let path = format!("/approve/{}", again["id"].as_str().unwrap());
    press(&path, "no").await;
    assert_eq!(lab.count(given).await, 2);

    let end = json!({ "id": issue["id"], "expected": issue["rev"], "status": "canceled" });
    data(lab.browser_op(&hub.cookie, "issue.transition", &end).await);
    let (refused, _) = hub.call(other, "railway/get-logs").await;
    assert_eq!(refused["error"]["code"], "forbidden");
    assert_eq!(lab.count(given).await, 0);
}

/// A signed call of the app or of an agent, like `Device::op` for what is no operation.
async fn signed(lab: &Lab, who: &Device, method: &str, path: &str, body: String) -> Res {
    let (bearer, token) = (who.bearer(), who.text("access_token"));
    let extra = [("authorization", bearer.as_str())];
    let kind = "application/json";
    lab.proven(&who.key, method, path, kind, body, token, &extra)
        .await
}

/// The page Access and the app show each way to whoever has a part in it, and one press ends it.
#[tokio::test]
async fn access_says_who_may_use_what_and_one_press_ends_it() {
    let hub = Hub::ready().await;
    let lab = &hub.lab;
    let agent = format!("agent:{}", hub.other.text("actor_id"));
    hub.press("railway", &[("action", "give"), ("role", &agent)])
        .await
        .is(303);
    let ask = [("action", "ask"), ("role", "everyone")];
    hub.press("railway", &ask).await.is(303);
    let (answer, failed) = hub.call(&hub.agent, "railway/get-logs").await;
    assert!(!failed, "{answer}");

    let page = async |cookie: &str| {
        let page = lab.get("/access", cookie).await.is(200);
        check_page("access", &page);
        page
    };
    let all = page(&hub.cookie).await.body;
    for words in [
        "href=\"/tools/railway\"",
        "You and your agents<small>May look · Until somebody ends it · Last used just now",
        "Codex, agent of ben<small>May look · Until",
        "Everyone here<small>May ask · Until",
        // What can still be connected stands under it.
        "href=\"/tools/context7\"",
    ] {
        assert!(all.contains(words), "{words}: {all}");
    }
    assert_eq!(all.matches(">End</button>").count(), 3);
    // Somebody else learns of what is theirs, and ends that and nothing more.
    let theirs = page(&hub.other_cookie).await;
    assert!(theirs.body.contains("Codex, agent of ben") && theirs.body.contains("Everyone here"));
    assert!(!theirs.body.contains("You and your agents") && !theirs.body.contains("Connect<"));
    assert_eq!(theirs.body.matches(">End</button>").count(), 1);
    let buttons = |body: &str| -> Vec<String> {
        let all = body.split("value=\"end:").skip(1);
        all.map(|rest| format!("end:{}", rest.split('"').next().unwrap()))
            .collect()
    };
    let press = async |cookie: &str, csrf: String, action: &str| {
        let form = [("csrf", csrf.as_str()), ("action", action)];
        lab.submit("/access", cookie, &form).await
    };
    let own = buttons(&theirs.body).remove(0);
    let left = "SELECT count(*) FROM passes WHERE workspace_id=$1 AND ended_at IS NULL";
    for other in buttons(&all).iter().filter(|one| **one != own) {
        let csrf = theirs.hidden("csrf");
        press(&hub.other_cookie, csrf, other).await.is(303);
    }
    assert_eq!(lab.count(left).await, 3, "not theirs to end");
    press(&hub.other_cookie, "made-up".into(), &own)
        .await
        .is(403);
    let csrf = theirs.hidden("csrf");
    press(&hub.other_cookie, csrf, &own).await.is(303);
    assert_eq!(lab.count(left).await, 2);
    let (refused, _) = hub.call(&hub.other, "railway/get-logs").await;
    assert_eq!(refused["error"]["code"], "forbidden", "they may still ask");
    lab.get("/access", "").await.is(200); // the sign-in

    // The app reads the same. An agent, or a token without its key, reads nothing.
    let app = lab.connect(&hub.cookie, "Zack for Mac", "zack-app").await;
    let list = signed(lab, &app, "GET", "/api/v1/access", String::new()).await;
    let list = list.is(200).json();
    let things = list["things"].as_array().unwrap();
    assert_eq!(things.len(), 1, "{list}");
    assert_eq!(things[0]["name"], "Railway");
    let ways = things[0]["ways"].as_array().unwrap();
    assert_eq!(ways.len(), 2);
    assert_eq!(ways[0]["to"]["person"]["me"], true);
    let refused = signed(lab, &hub.agent, "GET", "/api/v1/access", String::new()).await;
    refused.is(403);
    assert!(app.read(lab, "/api/v1/access").await.status != 200);
    let end = json!({ "kind": "service", "thing": things[0]["id"], "way": ways[0]["id"] });
    let press = async |who: &Device, end: &Value| {
        signed(lab, who, "POST", "/api/v1/access/end", end.to_string()).await
    };
    press(&hub.agent, &end).await.is(403);
    press(&app, &end).await.is(200);
    press(&app, &end).await.is(404);
    let (refused, _) = hub.call(&hub.agent, "railway/get-logs").await;
    assert_eq!(
        refused["error"]["code"], "forbidden",
        "from one call to the next"
    );
    // A service as a whole goes on its own page only.
    let all = json!({ "kind": "service", "thing": things[0]["id"], "way": null });
    press(&app, &all).await.is(400);
    let noted = "SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op='access.end'";
    assert_eq!(lab.count(noted).await, 2);
}
/// Access that others get says when it ends, and does.
#[tokio::test]
async fn access_has_an_end() {
    let hub = Hub::ready().await;
    let lab = &hub.lab;
    let ends = async |level: &str, to: &str| -> Option<TimeDelta> {
        let until: Option<zack_proto::Time> = sqlx::query_scalar(
            "SELECT until FROM passes WHERE workspace_id=$1 AND level=$2 AND to_kind=$3 AND ended_at IS NULL",
        )
        .bind(lab.ws)
        .bind(level)
        .bind(to)
        .fetch_one(&lab.pool)
        .await
        .unwrap();
        until.map(|at| at - Utc::now())
    };
    let near = |found: Option<TimeDelta>, hours: i64| {
        let found = found.expect("an end").num_minutes();
        assert!((hours * 60 - 5..=hours * 60).contains(&found), "{found}");
    };
    let members = |action, more: Option<(&'static str, &'static str)>| {
        let mut all = vec![("action", action), ("role", "members")];
        all.extend(more);
        all
    };
    hub.press("railway", &members("work", Some(("work", "8h"))))
        .await
        .is(303);
    near(ends("work", "role").await, 8);
    // The same again takes the place of the first, and changing things ends by itself.
    hub.press("railway", &members("work", None)).await.is(303);
    near(ends("work", "role").await, 7 * 24);
    hub.press("railway", &members("work", Some(("work", "9y"))))
        .await
        .is(400);
    hub.press("railway", &members("give", Some(("give", "stop"))))
        .await
        .is(303);
    assert_eq!(ends("look", "role").await, None);
    // The page says it to the owner, and to a member who has it by their role.
    for cookie in [&hub.cookie, &hub.other_cookie] {
        let page = lab.get("/tools/railway", cookie).await.is(200).body;
        assert!(page.contains("May change things. Ends "), "{page}");
        assert!(page.contains("May look. Until a person ends it"), "{page}");
    }
    // One that belongs to another service is not there.
    let id: Id = sqlx::query_scalar(
        "SELECT id FROM passes WHERE workspace_id=$1 AND level='work' AND ended_at IS NULL",
    )
    .bind(lab.ws)
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    let end = [("action", "end"), ("value", &*id.to_string())];
    hub.press("context7", &end).await.is(404);

    // Over at once when the time is.
    assert!(!hub.call(&hub.other, "railway/redeploy").await.1);
    sqlx::query("UPDATE passes SET until=clock_timestamp() WHERE id=$1")
        .bind(id)
        .execute(&lab.pool)
        .await
        .unwrap();
    assert!(hub.call(&hub.other, "railway/redeploy").await.1);

    // What an agent asks for without an issue ends after a week.
    let ask = json!({ "id": Id::new_v4(), "to": hub.owner, "question": "May I read the logs?",
        "open": [{ "kind": "service", "name": "railway", "level": "look" }],
        "deadline": Utc::now() + TimeDelta::hours(1) });
    let sent = hub
        .other
        .op(lab, "request.ask", ask, "asks-week-0000001")
        .await;
    let sent = data(sent);
    let card = lab
        .get(
            &format!("/approve/{}", sent["id"].as_str().unwrap()),
            &hub.cookie,
        )
        .await
        .is(200);
    assert!(card.body.contains("It ends after 7 days."), "{}", card.body);
    let yes = json!({ "id": sent["id"], "expected": sent["rev"], "reply": { "type": "allow" } });
    data(lab.browser_op(&hub.cookie, "request.answer", &yes).await);
    near(ends("look", "agent").await, 7 * 24);
}

/// An agent whose person wants to approve what it does changes nothing at a service without a yes.
#[tokio::test]
async fn the_switch_for_approval_counts_for_services() {
    let hub = Hub::ready().await;
    let lab = &hub.lab;
    hub.press("railway", &[("action", "work"), ("role", "members")])
        .await
        .is(303);
    sqlx::query("UPDATE actors SET policy='{\"commit\":false}' WHERE workspace_id=$1 AND kind='agent' AND owner_id=$2")
        .bind(lab.ws)
        .bind(hub.owner)
        .execute(&lab.pool)
        .await
        .unwrap();
    let (refused, failed) = hub.call(&hub.agent, "railway/redeploy").await;
    assert!(failed);
    assert_eq!(refused["error"]["code"], "forbidden", "{refused}");
    assert_eq!(hub.calls(), 0);
    let found = hub.find(&hub.agent, json!({ "query": "deploys" })).await;
    let line = "railway/redeploy  Deploys a service again.  asks first";
    assert!(found["tools"].to_string().contains(line), "{found}");
    // Looking stays free, and so does the agent of somebody who did not switch it on.
    assert!(!hub.call(&hub.agent, "railway/get-logs").await.1);
    assert!(!hub.call(&hub.other, "railway/redeploy").await.1);
    assert_eq!(hub.calls(), 2);

    // One yes in the browser is one call.
    let arguments = json!({ "service": "web" });
    let ask = json!({ "id": Id::new_v4(), "to": hub.owner, "question": "May I deploy?",
        "call": { "name": "railway/redeploy", "arguments": arguments },
        "deadline": Utc::now() + TimeDelta::hours(1) });
    let sent = data(
        hub.agent
            .op(lab, "request.ask", ask, "asks-switch-00001")
            .await,
    );
    let path = format!("/approve/{}", sent["id"].as_str().unwrap());
    let card = lab.get(&path, &hub.cookie).await.is(200).body;
    assert!(card.contains("This changes something there."), "{card}");
    assert!(!card.contains("delete something for good"));
    let yes = json!({ "id": sent["id"], "expected": sent["rev"], "reply": { "type": "allow" } });
    data(lab.browser_op(&hub.cookie, "request.answer", &yes).await);
    for (key, failed) in [("deploys-00000001", false), ("deploys-00000002", true)] {
        let input =
            json!({ "name": "railway/redeploy", "arguments": arguments, "approved": sent["id"] });
        let sent = json!({ "op": "tool.call", "input": input, "idempotency_key": key });
        let answer = hub.agent.tool(lab, "/mcp", "zack_write", sent).await;
        assert_eq!(answer.1, failed, "{}", answer.0);
    }
    assert_eq!(hub.calls(), 3);
}

/// Whoever may change things still asks for every call that could delete something, and one yes in the
/// browser is one call with exactly what stood on the card.
#[tokio::test]
async fn a_call_that_could_delete_something_waits_for_a_yes() {
    let hub = Hub::ready().await;
    let lab = &hub.lab;
    let (agent, other) = (&hub.agent, &hub.other);
    // Nobody may do more with the look they have.
    let (refused, _) = hub.call(agent, "railway/redeploy").await;
    let step = refused["error"]["next_step"].as_str().unwrap();
    assert!(step.contains("\"level\":\"work\""), "{step}");
    hub.press("railway", &[("action", "work"), ("role", "members")])
        .await
        .is(303);
    let page = hub.page().await;
    assert!(page.contains("May change things"), "{page}");
    assert!(page.contains("Asks first."), "{page}");

    let found = hub.find(agent, json!({ "query": "deploys changes" })).await;
    let found = found["tools"].to_string();
    for line in [
        "railway/redeploy  Deploys a service again.  changes",
        "railway/status  Says nothing about what it changes.  asks first",
    ] {
        assert!(found.contains(line), "{found}");
    }
    let (answer, failed) = hub.call(agent, "railway/redeploy").await;
    assert!(!failed, "{answer}");
    // Changing something is no way around the switch for secrets.
    assert!(hub.call(agent, "railway/list-variables").await.1);
    assert_eq!(hub.calls(), 1);

    let with = json!({ "service": "web", "note": "<b>all of it</b>" });
    let makes = async |who: &Device, arguments: &Value, approved: Option<&Value>| {
        let mut input = json!({ "name": "railway/status", "arguments": arguments });
        if let Some(id) = approved {
            input["approved"] = id.clone();
        }
        let key = format!("makes-{}", Id::new_v4());
        let sent = json!({ "op": "tool.call", "input": input, "idempotency_key": key });
        let (answer, failed) = who.tool(lab, "/mcp", "zack_write", sent).await;
        (
            answer["error"]["code"].as_str().map(str::to_owned),
            answer,
            failed,
        )
    };
    let (code, answer, _) = makes(agent, &with, None).await;
    assert_eq!(code.as_deref(), Some("forbidden"));
    let step = answer["error"]["next_step"].as_str().unwrap();
    assert!(
        step.contains("request.ask to your person with call"),
        "{step}"
    );

    let ask = |to: Id, name: &str| {
        json!({ "id": Id::new_v4(), "to": to, "question": "May I clean up?",
            "call": { "name": name, "arguments": with }, "deadline": Utc::now() + TimeDelta::hours(1) })
    };
    let sends = async |who: &Device, input: &Value| {
        let key = format!("asks-{}", Id::new_v4());
        who.op(lab, "request.ask", input.clone(), &key).await
    };
    // What needs no question gets no card, and nobody decides for the agent of somebody else.
    sends(agent, &ask(hub.owner, "railway/redeploy"))
        .await
        .is(400);
    sends(agent, &ask(hub.owner, "railway/nothing"))
        .await
        .is(404);
    let ben: Id = sqlx::query_scalar("SELECT id FROM actors WHERE workspace_id=$1 AND name='ben'")
        .bind(lab.ws)
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    sends(agent, &ask(ben, "railway/status")).await.is(403);

    let press = async |cookie: &str, id: &Value, action: &str| {
        let path = format!("/approve/{}", id.as_str().unwrap());
        let card = lab.get(&path, cookie).await.is(200);
        let (csrf, rev) = (card.hidden("csrf"), card.hidden("rev"));
        let form = [
            ("csrf", &*csrf),
            ("rev", &*rev),
            ("action", action),
            ("answer", "Yes, do it"),
        ];
        lab.submit(&path, cookie, &form).await.is(303);
        card
    };
    let asked = ask(ben, "railway/status");
    let sent = data(sends(other, &asked).await);
    let id = &asked["id"];
    // Before the yes, and for whoever tries to say it in the place of the person.
    assert_eq!(
        makes(other, &with, Some(id)).await.0.as_deref(),
        Some("forbidden")
    );
    let yes = json!({ "id": id, "expected": sent["rev"], "reply": { "type": "allow" } });
    let app = lab.connect(&hub.other_cookie, "Zack", "zack-app").await;
    for (who, key) in [(other, "allows-itself-001"), (&app, "allows-in-app-001")] {
        who.op(lab, "request.answer", yes.clone(), key)
            .await
            .is(403);
    }
    let card = press(&hub.other_cookie, id, "allow").await;
    check_page("a card for one call", &card);
    for part in [
        "railway/status",
        "&lt;b&gt;all of it&lt;/b&gt;",
        "Railway says",
        "Allow this call",
        "delete something for good",
    ] {
        assert!(card.body.contains(part), "{part} {}", card.body);
    }
    assert_eq!(hub.calls(), 1);

    // Only this agent, only exactly this, and only once.
    let more = json!({ "service": "database" });
    assert_eq!(
        makes(other, &more, Some(id)).await.0.as_deref(),
        Some("forbidden")
    );
    assert_eq!(
        makes(agent, &with, Some(id)).await.0.as_deref(),
        Some("forbidden")
    );
    let both = tokio::join!(makes(other, &with, Some(id)), makes(other, &with, Some(id)));
    assert!(both.0.2 != both.1.2, "{both:?}");
    assert_eq!(
        makes(other, &with, Some(id)).await.0.as_deref(),
        Some("consumed")
    );
    assert_eq!(hub.calls(), 2);
    assert_eq!(
        hub.service.world().calls[1],
        ("status".into(), with.clone())
    );

    // Words are no yes, a yes ends after an hour, and it goes with the access.
    let decided = async |action: &str| {
        let asked = ask(ben, "railway/status");
        data(sends(other, &asked).await);
        press(&hub.other_cookie, &asked["id"], action).await;
        asked["id"].clone()
    };
    for (action, said) in [("answer", "No. Yes, do it"), ("no", "No")] {
        let id = decided(action).await;
        let read = json!({ "id": id });
        let key = format!("reads-{}", Id::new_v4());
        let read = data(other.op(lab, "request.list", read, &key).await);
        assert_eq!(read["items"][0]["outcome"]["text"], said, "{read}");
        assert_eq!(
            makes(other, &with, Some(&id)).await.0.as_deref(),
            Some("forbidden")
        );
    }
    let id = decided("allow").await;
    let old = "UPDATE requests SET body=jsonb_set(body,'{_allowed}',to_jsonb(clock_timestamp()-interval '61 minutes'))
        WHERE workspace_id=$1 AND body ? '_allowed'";
    lab.exec(old).await;
    assert_eq!(
        makes(other, &with, Some(&id)).await.0.as_deref(),
        Some("forbidden")
    );
    let id = decided("allow").await;
    lab.exec("UPDATE passes SET ended_at=clock_timestamp() WHERE workspace_id=$1 AND level='work'")
        .await;
    assert_eq!(
        makes(other, &with, Some(&id)).await.0.as_deref(),
        Some("not_found")
    );
    assert_eq!(hub.calls(), 2);
}

impl Hub {
    /// Presses Sign in with Google and allows it there as `email`. Returns where the browser comes back to.
    async fn allow_google(&self, cookie: &str, email: &str) -> String {
        let path = "/google/mail";
        let csrf = self.lab.get(path, cookie).await.is(200).hidden("csrf");
        let press = [("csrf", csrf.as_str()), ("action", "connect")];
        let page = self.lab.submit(path, cookie, &press).await.is(200);
        check_page("google, on to it", &page);
        let at = page.body.find("href=\"https://").expect("a way on") + 6;
        let address = page.body[at..].split('"').next().unwrap();
        let address = reqwest::Url::parse(&address.replace("&amp;", "&")).unwrap();
        assert_eq!(address.host_str(), Some("accounts.google.com"));
        let asked: HashMap<String, String> = address.query_pairs().into_owned().collect();
        for (name, value) in [
            ("client_id", GOOGLE),
            (
                "scope",
                "openid email https://www.googleapis.com/auth/gmail.readonly",
            ),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("code_challenge_method", "S256"),
        ] {
            assert_eq!(asked[name], value);
        }
        self.service.world().challenge = asked["code_challenge"].clone();
        let (state, iss) = (&asked["state"], "https%3A%2F%2Faccounts.google.com");
        format!("/google/callback?code={email}&state={state}&iss={iss}")
    }
    async fn google(&self, cookie: &str, email: &str) -> Res {
        let back = self.allow_google(cookie, email).await;
        self.lab.get(&back, cookie).await
    }
    async fn set_up_google(&self, id: &str, secret: &str) -> Res {
        let csrf = self.lab.get("/google", &self.cookie).await.hidden("csrf");
        let form = [
            ("csrf", csrf.as_str()),
            ("action", "set"),
            ("name", id),
            ("value", secret),
        ];
        self.lab.submit("/google", &self.cookie, &form).await
    }
    /// The access token that Google gave this account last.
    fn token_of(&self, email: &str) -> String {
        let world = self.service.world();
        let mut all = world.google.people.values();
        let (_, token) = all.find(|(who, _)| who == email).unwrap();
        format!("Bearer {token}")
    }
    fn used(&self) -> String {
        let world = self.service.world();
        world.google.used.last().cloned().unwrap_or_default()
    }
    /// With Gmail connected and open to everybody, and nobody signed in.
    async fn with_gmail() -> Self {
        let hub = Self::new().await;
        hub.set_up_google(GOOGLE, SECRET).await.is(303);
        hub.press("gmail", &[("action", "connect")]).await.is(303);
        hub.press("gmail", &[("action", "everyone")]).await.is(303);
        hub
    }
}
const ACCOUNTS: &str = "SELECT count(*) FROM google_accounts WHERE workspace_id=$1";

/// Everybody has their own mail, and an agent only ever gets that of its person.
#[tokio::test]
async fn an_agent_reads_the_mail_of_its_own_person_only() {
    let hub = Hub::new().await;
    let (lab, tool) = (&hub.lab, "gmail/get-logs");
    // First an owner or admin enters what Google knows Zack as.
    let page = lab.get("/tools/gmail", &hub.cookie).await.is(200);
    assert!(page.body.contains("Set up Google"), "{}", page.body);
    let page = lab.get("/google", &hub.other_cookie).await.is(200);
    assert!(!page.body.contains("name=\"csrf\""));
    let page = hub.set_up_google("somebody", SECRET).await.is(200);
    assert!(page.body.contains("not a client ID"));
    hub.set_up_google(GOOGLE, SECRET).await.is(303);
    check_page("google", &lab.get("/google", &hub.cookie).await.is(200));
    hub.press("gmail", &[("action", "connect")]).await.is(303);
    hub.press("gmail", &[("action", "everyone")]).await.is(303);
    let page = lab.get("/tools/gmail", &hub.cookie).await.is(200);
    check_page("tools, Gmail", &page);
    // It only looks, so what could change something is not even there.
    assert!(!page.body.contains("May change things") && !page.body.contains("redeploy"));
    assert!(page.body.contains("Sign in with Google"));
    let work = [("action", "work"), ("role", "everyone")];
    hub.press("gmail", &work).await.is(400);
    let (none, _) = hub.call(&hub.agent, "gmail/redeploy").await;
    assert_eq!(none["error"]["code"], "not_found", "{none}");

    // Nobody signed in, so nothing is asked for at Google.
    for who in [&hub.agent, &hub.other] {
        let (refused, _) = hub.call(who, tool).await;
        assert_eq!(refused["error"]["code"], "forbidden", "{refused}");
        let step = refused["error"]["next_step"].as_str().unwrap();
        assert!(
            step.contains("your person") && step.contains("/tools/gmail"),
            "{step}"
        );
    }
    assert!(hub.service.world().google.used.is_empty());
    hub.google(&hub.cookie, "mara@mail.test").await.is(303);
    assert!(!hub.call(&hub.agent, tool).await.1);
    assert_eq!(hub.used(), hub.token_of("mara@mail.test"));
    // The agent of somebody else gets nothing of it, whoever gave them Gmail.
    assert!(hub.call(&hub.other, tool).await.1);
    assert_eq!(hub.service.world().google.used.len(), 1);
    let page = lab.get("/tools/gmail", &hub.other_cookie).await.is(200);
    assert!(!page.body.contains("mara@mail.test"));
    hub.google(&hub.other_cookie, "ben@mail.test").await.is(303);
    for (who, email) in [
        (&hub.other, "ben@mail.test"),
        (&hub.agent, "mara@mail.test"),
    ] {
        let (answer, failed) = hub.call(who, tool).await;
        assert!(!failed, "{answer}");
        assert_eq!(hub.used(), hub.token_of(email));
    }

    // No page and no row has a token or the secret in it.
    let page = lab.get("/tools/gmail", &hub.cookie).await.is(200);
    assert!(page.body.contains("mara@mail.test"));
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT to_jsonb(t)::text FROM google_accounts t WHERE workspace_id=$1
         UNION ALL SELECT to_jsonb(t)::text FROM google_clients t WHERE workspace_id=$1
         UNION ALL SELECT to_jsonb(t)::text FROM audit_events t WHERE workspace_id=$1",
    )
    .bind(lab.ws)
    .fetch_all(&lab.pool)
    .await
    .unwrap();
    for text in [&page.body, &rows.concat()] {
        assert!(!text.to_lowercase().contains("canary"), "{text}");
    }
    // A new root key keeps all of it.
    let mut both = VaultRoot::new(2, [43; 32]);
    both.previous_keys.push((1, [42; 32]));
    let count = zack_server::vault::rewrap(&lab.pool, &both, Some(lab.ws)).await;
    assert_eq!(count, Ok(3));

    // Whoever leaves takes theirs along, and another client ends all of them.
    let (ida, email) = lab.human("ida", "member").await;
    let cookie = lab.sign_in(&email).await;
    hub.google(&cookie, "ida@mail.test").await;
    let path = format!("/people/{ida}");
    let csrf = lab.get(&path, &hub.cookie).await.is(200).hidden("csrf");
    let remove = [("csrf", csrf.as_str()), ("action", "remove")];
    lab.submit(&path, &hub.cookie, &remove).await.is(303);
    assert_eq!(lab.count(ACCOUNTS).await, 2);
    hub.set_up_google("456-def.apps.googleusercontent.com", SECRET)
        .await
        .is(303);
    assert_eq!(lab.count(ACCOUNTS).await, 0);
}

/// One renewal for many calls, and every way in which a sign-in at Google ends.
#[tokio::test]
async fn a_sign_in_at_google_is_renewed_and_ends() {
    let hub = Hub::with_gmail().await;
    let (lab, tool) = (&hub.lab, "gmail/get-logs");
    let email = "mara@mail.test";
    // Not with a box left empty, not in the place of somebody else, and only once.
    hub.service.world().google.withheld = true;
    let page = hub.google(&hub.cookie, email).await.is(200);
    assert!(
        page.body.contains("a box there was left empty"),
        "{}",
        page.body
    );
    hub.service.world().google.withheld = false;
    let back = hub.allow_google(&hub.cookie, email).await;
    lab.get(&back, &hub.other_cookie).await.is(410);
    let wrong = back.replace("accounts.google", "evil");
    let page = lab.get(&wrong, &hub.cookie).await.is(200);
    assert!(page.body.contains("Google did not allow it"));
    lab.get(&back, &hub.cookie).await.is(410);
    // The way back of a service takes no sign-in of Google.
    let back = hub.allow_google(&hub.cookie, email).await;
    let other = back.replace("/google/", "/tools/");
    lab.get(&other, &hub.cookie).await.is(410);
    assert_eq!(lab.count(ACCOUNTS).await, 0);

    hub.service.world().google.lasts = 1;
    hub.google(&hub.cookie, email).await.is(303);
    hub.service.world().google.lasts = 3600;
    let calls = (0..20).map(|_| hub.call(&hub.agent, tool));
    for (answer, failed) in futures_util::future::join_all(calls).await {
        assert!(!failed, "{answer}");
    }
    assert_eq!(hub.service.world().google.renewals, 1);
    // Google took the token back before its time. Zack asks for another one.
    for (_, token) in hub.service.world().google.people.values_mut() {
        *token = "gone".into();
    }
    assert!(!hub.call(&hub.agent, tool).await.1);
    assert_eq!(hub.service.world().google.renewals, 2);
    // It ends there, so the person is asked again.
    hub.service.world().google.people.clear();
    let (refused, _) = hub.call(&hub.agent, tool).await;
    assert_eq!(refused["error"]["code"], "forbidden", "{refused}");
    let page = lab.get("/tools/gmail", &hub.cookie).await.is(200);
    assert!(page.body.contains("Google ended your sign-in"));

    hub.google(&hub.cookie, email).await.is(303);
    assert!(!hub.call(&hub.agent, tool).await.1);
    let page = lab.get("/google/mail", &hub.cookie).await.is(200);
    let csrf = page.hidden("csrf");
    let press = [("csrf", csrf.as_str()), ("action", "disconnect")];
    lab.submit("/google/mail", &hub.cookie, &press)
        .await
        .is(303);
    assert!(hub.call(&hub.agent, tool).await.1);
    assert_eq!(lab.count(ACCOUNTS).await, 0);
    let mut heard = false;
    for _ in 0..50 {
        heard = hub.service.world().google.revoked.len() == 1;
        if heard {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(heard, "Google was told");
    // Disconnecting the service ends it for everybody.
    hub.google(&hub.other_cookie, "ben@mail.test").await.is(303);
    hub.press("gmail", &[("action", "disconnect")])
        .await
        .is(303);
    assert_eq!(lab.count(ACCOUNTS).await, 0);
}

/// An owner enters an address that Zack does not know, with a key or with the sign-in it asks for.
#[tokio::test]
async fn an_owner_adds_a_service_by_its_address() {
    let hub = Hub::new().await;
    let lab = &hub.lab;
    let add = async |cookie: &str, name: &str, address: &str, key: &str| {
        // Whoever may not add one gets no form either.
        let page = lab.get("/tools/another", cookie).await;
        let csrf = match page.status.as_u16() {
            200 => page.hidden("csrf"),
            _ => "made-up".into(),
        };
        let form = [
            ("csrf", csrf.as_str()),
            ("action", "add"),
            ("name", name),
            ("endpoint", address),
            ("value", key),
        ];
        lab.submit("/tools/another", cookie, &form).await
    };
    let own = "https://other.test";
    add(&hub.other_cookie, "Books", own, "").await.is(403);
    for (name, address, says) in [
        ("Railway", own, "already a service"),
        ("callback", own, "The name starts"),
        ("<b>x", own, "The name starts"),
        ("Books", "http://other.test", "The address starts"),
        ("Books", "https://other.test:8443", "The address starts"),
        ("Books", "https://10.0.0.7", "The address starts"),
        ("Books", "https://other.test?key=1", "The address starts"),
        ("Books", "https://inside.test", "not public"),
    ] {
        let page = add(&hub.cookie, name, address, "").await.is(200);
        assert!(page.body.contains(says), "{name} {address}: {}", page.body);
    }
    // With a key. A wrong one is said at once.
    hub.service.world().token = "own-key/CANARY+1".into();
    hub.service.world().lasts = 86_400;
    let page = add(&hub.cookie, "Our Books", own, "wrong-key")
        .await
        .is(200);
    assert!(page.body.contains("did not allow it"), "{}", page.body);
    add(&hub.cookie, "Our Books", own, "own-key/CANARY+1")
        .await
        .is(303);
    let page = lab.get("/tools/our-books", &hub.cookie).await.is(200);
    check_page("tools, an own service", &page);
    assert!(page.body.contains("other.test") && page.body.contains("Who may use Our Books?"));
    // It is closed until somebody says who may use it, and not even its name is told before.
    lab.get("/tools/our-books", &hub.other_cookie).await.is(404);
    assert!(hub.call(&hub.agent, "our-books/get-logs").await.1);
    hub.press("our-books", &[("action", "me")]).await.is(303);
    let (echo, failed) = hub.call(&hub.agent, "our-books/echo").await;
    assert!(!failed, "{echo}");
    assert!(
        !echo.to_string().to_lowercase().contains("canary"),
        "{echo}"
    );
    assert_eq!(
        hub.call(&hub.other, "our-books/echo").await.0["error"]["code"],
        "not_found"
    );
    // On the page Access whoever may only ask learns the name, whatever the others may do. An agent
    // that may use it changes nothing of that, and its owner can end it.
    let buttons = |body: &str| -> Vec<String> {
        let all = body.split("value=\"end:").skip(1);
        all.map(|rest| format!("end:{}", rest.split('"').next().unwrap()))
            .collect()
    };
    let theirs = async || lab.get("/access", &hub.other_cookie).await.is(200);
    let codex = format!("agent:{}", hub.other.text("actor_id"));
    let agent_only = [("action", "give"), ("role", &*codex)];
    hub.press("our-books", &agent_only).await.is(303);
    let list = theirs().await;
    assert!(list.body.contains("Our Books") && list.body.contains("Codex, agent of ben"));
    assert!(!list.body.contains("/tools/our-books") && !list.body.contains("other.test"));
    assert_eq!(buttons(&list.body).len(), 1);
    let ask = [("action", "ask"), ("role", "everyone")];
    hub.press("our-books", &ask).await.is(303);
    let list = theirs().await;
    check_page("access, only asking", &list);
    assert!(list.body.contains("Everyone here<small>May ask"));
    assert!(!list.body.contains("other.test"), "{}", list.body);
    lab.get("/tools/our-books", &hub.other_cookie).await.is(200);
    let bens = lab
        .connect(&hub.other_cookie, "Zack for Mac", "zack-app")
        .await;
    let told = signed(lab, &bens, "GET", "/api/v1/access", String::new()).await;
    let told = told.is(200).json();
    let told = &told["things"][0];
    assert_eq!(
        (&told["name"], &told["about"], &told["state"]),
        (&json!("Our Books"), &json!(""), &json!("named"))
    );
    let all = lab.get("/access", &hub.cookie).await.is(200);
    assert!(all.body.contains("other.test"), "{}", all.body);
    // Nobody puts another address under a name that people already gave access to.
    let page = add(&hub.cookie, "our books", "https://mcp.context7.com/mcp", "")
        .await
        .is(200);
    assert!(page.body.contains("already a service"));
    // What appears later waits for a person.
    let new = tool("list-invoices", "New.", looks());
    hub.service.world().tools.push(new);
    hub.an_hour_later().await;
    assert!(!hub.call(&hub.agent, "our-books/get-logs").await.1);
    let (waits, _) = hub.call(&hub.agent, "our-books/list-invoices").await;
    assert_eq!(waits["error"]["code"], "forbidden", "{waits}");
    // The key does not work any more.
    hub.service.world().token = "another".into();
    assert!(hub.call(&hub.agent, "our-books/get-logs").await.1);
    let page = lab.get("/tools/our-books", &hub.cookie).await.is(200);
    assert!(page.body.contains("Sign in again") && page.body.contains("ended the sign-in"));
    // Without the grant of the agent this person may only ask, so its page has the name alone.
    let list = theirs().await;
    let (csrf, end) = (list.hidden("csrf"), buttons(&list.body).remove(0));
    let press = [("csrf", csrf.as_str()), ("action", end.as_str())];
    lab.submit("/access", &hub.other_cookie, &press)
        .await
        .is(303);
    let page = lab.get("/tools/our-books", &hub.other_cookie).await;
    let page = page.is(200).body;
    assert!(
        page.contains("Our Books") && page.contains("May ask"),
        "{page}"
    );
    for hidden in [
        "other.test",
        "ended the sign-in",
        "Sign in again",
        "get-logs",
        "echo",
    ] {
        assert!(!page.contains(hidden), "{hidden}: {page}");
    }
    hub.press("our-books", &[("action", "disconnect")])
        .await
        .is(303);
    let left = "SELECT (SELECT count(*) FROM hub_accounts WHERE workspace_id=$1)
        +(SELECT count(*) FROM passes WHERE workspace_id=$1 AND ended_at IS NULL)";
    assert_eq!(lab.count(left).await, 0);
    assert!(
        !lab.get("/access", &hub.cookie)
            .await
            .body
            .contains("Our Books")
    );

    // Without a key it says itself where people sign in.
    let page = add(&hub.cookie, "Our Books", own, "").await.is(200);
    assert!(page.body.contains("Continue to Our Books"), "{}", page.body);
    let at = page.body.find("href=\"https://").expect("a way on") + 6;
    let address = page.body[at..].split('"').next().unwrap();
    let address = reqwest::Url::parse(&address.replace("&amp;", "&")).unwrap();
    let asked: HashMap<String, String> = address.query_pairs().into_owned().collect();
    hub.service.world().challenge = asked["code_challenge"].clone();
    let state = &asked["state"];
    let back =
        format!("/tools/callback?code=c-1&state={state}&iss=https%3A%2F%2Fbackboard.railway.com");
    lab.get(&back, &hub.cookie).await.is(303);
    hub.press("our-books", &[("action", "me")]).await.is(303);
    let (answer, failed) = hub.call(&hub.agent, "our-books/get-logs").await;
    assert!(!failed, "{answer}");
}

/// "Its operations, reads and writes, answer HTTP 403" (docs/API_CONTRACT.md), by every way in.
#[tokio::test]
async fn no_tool_is_called_while_services_are_switched_off() {
    let hub = Hub::ready().await;
    let (answer, failed) = hub.call(&hub.agent, "railway/get-logs").await;
    assert!(!failed, "{answer}");
    let app = hub
        .lab
        .connect(&hub.cookie, "Zack for Mac", "zack-app")
        .await;
    let off = json!({ "part": "services", "on": false }).to_string();
    signed(&hub.lab, &app, "POST", "/api/v1/settings", off)
        .await
        .is(200);
    let before = hub.calls();
    let text = "Services is switched off in this workspace.";
    let find = json!({ "op": "tool.find", "input": { "query": "logs" } });
    let (told, failed) = hub.agent.tool(&hub.lab, "/mcp", "zack_read", find).await;
    assert!(failed && told.to_string().contains(text), "{told}");
    let (told, failed) = hub.call(&hub.agent, "railway/get-logs").await;
    let input = json!({ "name": "railway/get-logs", "arguments": {} });
    let rest = hub
        .agent
        .op(&hub.lab, "tool.call", input, "services-off-00001")
        .await;
    assert_eq!(hub.calls(), before, "the service was called: {told}");
    assert!(failed && told.to_string().contains(text), "{told}");
    assert!(rest.is(403).body.contains(text));
}

/// What a service said is kept for a while when it is long. An end of the access reaches it.
#[tokio::test]
async fn a_kept_answer_of_a_service_ends_with_the_access() {
    let hub = Hub::new().await;
    let long = tool("long", "Says a lot.", looks());
    hub.service.world().tools.push(long);
    hub.sign_in().await.is(303);
    let agent = format!("agent:{}", hub.other.text("actor_id"));
    hub.press("railway", &[("action", "give"), ("role", &agent)])
        .await
        .is(303);
    let (kept, failed) = hub.call(&hub.other, "railway/long").await;
    assert!(!failed, "{kept}");
    let file = kept["file"].as_str().expect("too long to be sent at once");
    let read = async || {
        let uri = json!({ "uri": format!("{file}?limit=262144") });
        let read = hub.other.rpc(&hub.lab, "/mcp", "resources/read", uri).await;
        read.to_string().contains("LONG_ANSWER")
    };
    assert!(read().await);
    let pass: Id = sqlx::query_scalar(
        "SELECT id FROM passes WHERE workspace_id=$1 AND to_actor=$2 AND ended_at IS NULL",
    )
    .bind(hub.lab.ws)
    .bind(hub.other.id("actor_id"))
    .fetch_one(&hub.lab.pool)
    .await
    .unwrap();
    let end = [("action", "end"), ("value", &*pass.to_string())];
    hub.press("railway", &end).await.is(303);
    let (_, failed) = hub.call(&hub.other, "railway/long").await;
    assert!(failed, "the access ended");
    assert!(!read().await, "the kept answer is still read");
}
