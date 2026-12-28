//! `key.call` through the real router, Postgres and TLS, against a service that writes
//! down every byte it receives.
use super::*;
use std::{collections::HashMap, sync::Mutex};
use tokio::{net::TcpListener, sync::Notify};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        self,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    },
};
use zack_server::calls::Outside;

const KEY: &str = "sk_live/CANARY+9948271";
const HOST: &str = "api.pay.test";

/// A certificate authority that lives as long as one test.
struct Pki {
    root: Vec<u8>,
    leaf: Vec<u8>,
    key: Vec<u8>,
}
impl Pki {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("zack-pki-{}", Id::new_v4().simple()));
        std::fs::create_dir(&dir).unwrap();
        let config = format!(
            "[req]\ndistinguished_name=dn\nprompt=no\n[dn]\nCN=Zack test\n\
             [ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\n\
             [leaf]\nbasicConstraints=critical,CA:FALSE\n\
             subjectAltName=DNS:{HOST},DNS:other.test,DNS:inside.test,DNS:mixed.test\n"
        );
        std::fs::write(dir.join("c.cnf"), config).unwrap();
        let openssl = |args: &str| {
            let done = std::process::Command::new("openssl")
                .args("req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -config c.cnf".split(' '))
                .args(args.split(' '))
                .current_dir(&dir)
                .output()
                .expect("openssl 3");
            let why = String::from_utf8_lossy(&done.stderr);
            assert!(done.status.success(), "{why}");
        };
        openssl("-extensions ca -keyout ca.key -out ca.pem");
        openssl("-extensions leaf -CA ca.pem -CAkey ca.key -keyout leaf.key -out leaf.pem");
        let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
        let pki = Self {
            root: read("ca.pem"),
            leaf: read("leaf.pem"),
            key: read("leaf.key"),
        };
        std::fs::remove_dir_all(&dir).unwrap();
        pki
    }
}

/// One request as it arrived.
#[derive(Clone, Debug)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    body: String,
}
impl Seen {
    fn all(&self, name: &str) -> Vec<&str> {
        let named = self.headers.iter().filter(|(n, _)| n == name);
        named.map(|(_, v)| v.as_str()).collect()
    }
}
struct Service {
    at: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    /// Lets `/slow` finish.
    go: Arc<Notify>,
}
impl Service {
    async fn start(pki: &Pki) -> Self {
        // Deprecated for its missing post-quantum key exchange, which a test does without.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from_pem_slice(&pki.leaf).unwrap()],
                PrivateKeyDer::from_pem_slice(&pki.key).unwrap(),
            )
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let service = Self {
            at: listener.local_addr().unwrap(),
            seen: Arc::default(),
            go: Arc::default(),
        };
        let (seen, go) = (service.seen.clone(), service.go.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (acceptor, seen, go) = (acceptor.clone(), seen.clone(), go.clone());
                tokio::spawn(async move {
                    if let Ok(mut tls) = acceptor.accept(stream).await {
                        let _ = serve(&mut tls, &seen, &go).await;
                        let _ = tls.shutdown().await;
                    }
                });
            }
        });
        service
    }
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}
fn basic(pair: &str) -> String {
    base64::Engine::encode(&base64::engine::general_purpose::STANDARD, pair)
}
async fn serve(
    tls: &mut tokio_rustls::server::TlsStream<tokio::net::TcpStream>,
    seen: &Mutex<Vec<Seen>>,
    go: &Notify,
) -> std::io::Result<()> {
    let mut raw = Vec::new();
    let head = loop {
        if tls.read_buf(&mut raw).await? == 0 {
            return Ok(());
        }
        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let text = String::from_utf8_lossy(&raw[..head]).into_owned();
    let mut lines = text.lines();
    let line = lines.next().unwrap().to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(": "))
        .map(|(n, v)| (n.to_ascii_lowercase(), v.to_owned()))
        .collect();
    let length = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .map_or(0, |(_, v)| v.parse().unwrap());
    while raw.len() < head + length {
        if tls.read_buf(&mut raw).await? == 0 {
            return Ok(());
        }
    }
    let body = String::from_utf8_lossy(&raw[head..]).into_owned();
    let path = line.split(' ').nth(1).unwrap().to_owned();
    seen.lock().unwrap().push(Seen {
        line,
        headers,
        body,
    });
    let whole = |status: &str, extra: &str, body: &str| {
        format!(
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\n{extra}\r\n{body}",
            body.len()
        )
    };
    let path = path.split('?').next().unwrap();
    let reply = match path {
        "/v1/refunds" => whole(
            "201 Created",
            "content-type: application/json\r\nrequest-id: req_1\r\nset-cookie: s=1\r\n",
            "{\"id\":\"re_1\"}",
        ),
        "/redirect" => whole("302 Found", "location: https://other.test/v1\r\n", ""),
        "/gzip" => whole("200 OK", "content-encoding: gzip\r\n", KEY),
        "/coded" => format!(
            "HTTP/1.1 200 OK\r\ntransfer-encoding: gzip, chunked\r\n\r\n{:x}\r\n{KEY}\r\n0\r\n\r\n",
            KEY.len()
        ),
        "/short" => "HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nhalf".into(),
        "/binary" => {
            tls.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\n\xff\xfe\x00")
                .await?;
            return tls.flush().await;
        }
        "/huge" => whole("200 OK", "", &"x".repeat(1024 * 1024 + 1)),
        "/silent" => {
            go.notified().await;
            return Ok(());
        }
        "/slow" => {
            // The key falls apart into two pieces on its way.
            let (a, b) = KEY.split_at(9);
            let start = format!(
                "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n6\r\nfirst \r\n{:x}\r\n{a}\r\n",
                a.len()
            );
            tls.write_all(start.as_bytes()).await?;
            tls.flush().await?;
            go.notified().await;
            format!("{:x}\r\n{b}\r\n6\r\n last \r\n0\r\n\r\n", b.len())
        }
        "/echo" => {
            let escaped = "sk_live%2FCANARY%2B9948271";
            let body = [
                KEY,
                escaped,
                &escaped.to_lowercase().replace("canary", "CANARY"),
                &KEY.replace('/', "\\/"),
                &basic(&format!("{KEY}:")),
                basic(&format!("{KEY}:")).trim_end_matches('='),
                &basic(&format!("user:{KEY}")),
                &basic(&format!("x{KEY}")),
                &basic(&format!("xx{KEY}yy")),
            ]
            .join("|");
            whole("200 OK", &format!("x-echo: <{KEY}>\r\n"), &body)
        }
        _ => whole("404 Not Found", "", "nothing here"),
    };
    tls.write_all(reply.as_bytes()).await?;
    tls.flush().await
}

/// A workspace whose key belongs to the service, and an agent.
struct Shop {
    lab: Lab,
    cookie: String,
    app: Device,
    agent: Device,
    service: Service,
    key: Value,
}
impl Shop {
    async fn new(place: &str) -> Self {
        Self::with(place, HOST, |pki, at| Outside {
            root: Some(pki.root.clone()),
            names: [HOST, "other.test", "inside.test", "mixed.test"]
                .map(|name| {
                    let found = match name {
                        "inside.test" => vec!["10.0.0.7:443".parse().unwrap()],
                        "mixed.test" => vec![at, "169.254.169.254:80".parse().unwrap()],
                        _ => vec![at],
                    };
                    (name.to_owned(), found)
                })
                .into(),
            open: vec![at],
        })
        .await
    }
    async fn with(
        place: &str,
        host: &str,
        outside: impl FnOnce(&Pki, SocketAddr) -> Outside,
    ) -> Self {
        let pki = Pki::new();
        let service = Service::start(&pki).await;
        let lab = Lab::new().await;
        let mut core = Core::new(lab.core.pool.clone(), Some(root()));
        core.public_origin = ORIGIN.into();
        core.dev_mode = true;
        let config = ServerConfig {
            outside: Some(outside(&pki, service.at)),
            ..ServerConfig::default()
        };
        let lab = lab.restarted(core, config);
        let (owner, cookie) = lab.owner().await;
        let app = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
        let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
        let collection = json!({ "id": Id::new_v4(), "expected": "0", "slug": "pay", "purpose": "Payments",
            "visible_to": [agent.text("actor_id")], "writers": [], "approvers": [owner] });
        app.op(&lab, "key.collection", collection, "shop-collection-01")
            .await
            .is(200);
        let value = json!({ "ref": "pay/KEY", "expected": "0", "value": KEY,
            "use": { "host": host, "place": place } });
        let stored = app.op(&lab, "key.set", value, "shop-key-set-00001").await;
        let key = stored.is(200).json()["data"].take();
        Self {
            lab,
            cookie,
            app,
            agent,
            service,
            key,
        }
    }
    /// The agent asks, and the person presses Approve on the page.
    async fn release(&self, show: bool) -> (Value, String) {
        let mut ask = json!({ "refs": [self.key], "minutes": 30, "reason": "Refund an order",
            "target": { "actor": self.agent.text("actor_id"), "connection": self.agent.text("connection_id") } });
        if show {
            ask["show"] = json!(true);
        }
        let idem = format!("shop-request-{}", Id::new_v4());
        let batch = self.agent.op(&self.lab, "key.request", ask, &idem).await;
        assert!(batch.status.is_success(), "{}", batch.body);
        let batch = batch.json()["data"].take();
        let path = format!("/approve/{}", batch["id"].as_str().unwrap());
        let page = self.lab.get(&path, &self.cookie).await.is(200);
        check_page("approve, key with a host", &page);
        let (csrf, rev) = (page.hidden("csrf"), page.hidden("rev"));
        let press = [
            ("csrf", csrf.as_str()),
            ("rev", &rev),
            ("action", "approve"),
            ("minutes", "30"),
        ];
        self.lab.submit(&path, &self.cookie, &press).await.is(303);
        (batch, page.body)
    }
    async fn call(&self, input: Value) -> Res {
        self.call_as(input, &format!("call-{}", Id::new_v4())).await
    }
    async fn call_as(&self, input: Value, idem: &str) -> Res {
        let (bearer, token) = (self.agent.bearer(), self.agent.text("access_token"));
        let extra = [
            ("authorization", bearer.as_str()),
            ("idempotency-key", idem),
        ];
        let body = input.to_string();
        self.lab
            .proven(
                &self.agent.key,
                "POST",
                "/api/v1/key/call",
                "application/json",
                body,
                token,
                &extra,
            )
            .await
    }
    /// The answer before its body has arrived.
    async fn open(&self, path: &str) -> axum::response::Response {
        let request = Request::post("/api/v1/key/call")
            .header(header::AUTHORIZATION, self.agent.bearer())
            .header(header::CONTENT_TYPE, "application/json")
            .header("idempotency-key", format!("open-{}", Id::new_v4()))
            .body(Body::from(get(path).to_string()))
            .unwrap();
        self.lab.router.clone().oneshot(request).await.unwrap()
    }
    async fn lease(&self) -> Value {
        let list = self
            .app
            .op(&self.lab, "key.list", json!({}), "shop-list-00000001")
            .await;
        list.is(200).json()["data"]["items"][0]["leases"][0].take()
    }
}
fn get(path: &str) -> Value {
    json!({ "ref": "pay/KEY", "method": "GET", "url": path })
}
fn sent_headers(res: &Res) -> Vec<(String, String)> {
    let bytes = keys::unb64(res.header("x-zack-headers")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
async fn piece(body: &mut Body) -> Option<Result<Vec<u8>, axum::Error>> {
    let frame = std::future::poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx)).await?;
    Some(frame.map(|f| f.into_data().unwrap_or_default().to_vec()))
}

#[tokio::test]
async fn the_agent_uses_a_key_it_never_gets() {
    let shop = Shop::new("bearer").await;
    let input = json!({ "ref": "pay/KEY", "method": "POST", "url": "/v1/refunds?expand=PATHMARK",
        "headers": { "Content-Type": "application/x-www-form-urlencoded", "x-note": "HEADERMARK" },
        "body": "charge=BODYMARK" });
    // Before somebody approved, nothing leaves.
    let early = shop.call(input.clone()).await.is(403);
    assert!(
        early.body.contains("zack keys request pay/KEY"),
        "{}",
        early.body
    );
    assert!(shop.service.seen().is_empty());

    let (batch, page) = shop.release(false).await;
    let says = "The agent may call api.pay.test for 30 minutes. It never sees the key.";
    assert_eq!(batch["says"], json!([says]));
    assert!(page.contains(says), "{page}");
    assert!(!page.contains("will see this key"));

    let done = shop
        .call_as(input.clone(), "refund-0000000001")
        .await
        .is(200);
    assert_eq!(done.header("x-zack-status"), "201");
    assert_eq!(done.body, "{\"id\":\"re_1\"}");
    // A foreign answer never acts as a page or a login of this server.
    assert_eq!(done.header("content-type"), "application/octet-stream");
    assert_eq!(done.header("x-content-type-options"), "nosniff");
    assert_eq!(done.header("set-cookie"), "");
    assert_eq!(
        sent_headers(&done),
        [
            ("content-type".into(), "application/json".into()),
            ("request-id".into(), "req_1".into())
        ]
    );
    let seen = shop.service.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].line, "POST /v1/refunds?expand=PATHMARK HTTP/1.1");
    assert_eq!(seen[0].all("authorization"), [format!("Bearer {KEY}")]);
    assert_eq!(seen[0].all("host"), [HOST]);
    assert_eq!(seen[0].all("accept-encoding"), ["identity"]);
    assert_eq!(seen[0].all("x-note"), ["HEADERMARK"]);
    assert_eq!(seen[0].body, "charge=BODYMARK");

    // The same idempotency key never pays twice.
    let again = shop.call_as(input, "refund-0000000001").await.is(410);
    assert_eq!(again.json()["error"]["code"], "consumed");
    assert!(again.body.contains("answered 201"), "{}", again.body);
    assert_eq!(shop.service.seen().len(), 1);

    // Receiving the key is refused, also with a proof and an open release.
    let lease = shop.lease().await;
    let redeem = json!({ "refs": [shop.key], "leases": [lease["id"]] });
    let refused = shop
        .agent
        .op(&shop.lab, "key.redeem", redeem, "shop-redeem-000001")
        .await
        .is(403);
    assert!(!refused.body.contains(KEY));

    // Written down: who, which key, where, how, when and the status. Nothing else.
    assert_eq!(
        (&lease["calls"]["count"], &lease["calls"]["last_status"]),
        (&json!(1), &json!(201))
    );
    let rows: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(k) FROM key_calls k WHERE workspace_id=$1")
            .bind(shop.lab.ws)
            .fetch_all(&shop.lab.pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 1);
    let row = rows[0].as_object().unwrap();
    let mut names: Vec<_> = row.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "actor_id",
            "answered_at",
            "connection_id",
            "host",
            "id",
            "idempotency_key",
            "key_ref",
            "key_version",
            "lease_id",
            "method",
            "started_at",
            "status",
            "workspace_id"
        ]
    );
    assert_eq!(row["actor_id"], shop.agent.text("actor_id"));
    assert_eq!(row["key_ref"], "pay/KEY");
    assert_eq!(
        (&row["host"], &row["method"]),
        (&json!(HOST), &json!("POST"))
    );
    let text = rows[0].to_string();
    for mark in ["PATHMARK", "HEADERMARK", "BODYMARK", "refunds", KEY] {
        assert!(!text.contains(mark), "{mark}");
    }
}

#[tokio::test]
async fn a_shown_key_is_announced_as_such() {
    let shop = Shop::new("bearer").await;
    let (batch, page) = shop.release(true).await;
    assert_eq!(batch["show"], true);
    assert!(page.contains("The agent will see this key."), "{page}");
    assert!(!page.contains("never sees"), "{page}");
    let redeem = json!({ "refs": [shop.key], "leases": [shop.lease().await["id"]] });
    let value = shop
        .agent
        .op(&shop.lab, "key.redeem", redeem, "shop-redeem-000001")
        .await
        .is(200);
    assert_eq!(value.json()["data"]["KEY"], KEY);
}

#[tokio::test]
async fn the_key_decides_where_a_request_goes() {
    let shop = Shop::new("header:X-Api-Key").await;
    shop.release(false).await;
    for (url, why) in [
        ("https://other.test/v1/refunds", "only sent to api.pay.test"),
        ("https://api.pay.test.other.test/", "only sent to"),
        ("https://api.pay.test@other.test/", "user and password"),
        ("https://api.pay.test:8443/v1", "port 443"),
        ("http://api.pay.test/v1", "https"),
        ("v1/refunds", "path"),
        ("", "path"),
    ] {
        let refused = shop.call(get(url)).await;
        assert!(refused.status.is_client_error(), "{url}: {}", refused.body);
        assert!(refused.body.contains(why), "{url}: {}", refused.body);
    }
    for (name, value) in [
        ("X-Api-Key", "mine"),
        ("Host", "other.test"),
        ("Authorization", "Bearer mine"),
        ("Connection", "x-api-key"),
        ("Transfer-Encoding", "chunked"),
        ("Content-Length", "0"),
        ("Upgrade", "websocket"),
        ("Proxy-Authorization", "x"),
        ("X-Forwarded-Host", "other.test"),
        ("Accept-Encoding", "gzip"),
        ("Range", "bytes=0-5"),
        ("Cookie", "a=b"),
        ("x-a", "1\r\nx-api-key: mine"),
    ] {
        let mut input = get("/v1/refunds");
        input["headers"] = json!({ name: value });
        let refused = shop.call(input).await;
        assert!(refused.status.is_client_error(), "{name}: {}", refused.body);
    }
    for method in ["CONNECT", "TRACE", "get", "GET /x HTTP/1.1\r\n"] {
        let mut input = get("/v1/refunds");
        input["method"] = json!(method);
        let refused = shop.call(input).await;
        assert!(refused.status.is_client_error(), "{method}");
    }
    assert!(shop.service.seen().is_empty(), "{:?}", shop.service.seen());

    // The full address of the right host works, and the key has its own header.
    let done = shop.call(get("https://api.pay.test/v1/refunds")).await;
    assert_eq!(done.is(200).header("x-zack-status"), "201");
    // Two slashes are the beginning of a path here and never another host.
    shop.call(get("//other.test/v1")).await.is(200);
    // A redirect comes back as it is.
    let moved = shop.call(get("/redirect")).await.is(200);
    assert_eq!(moved.header("x-zack-status"), "302");
    let location = ("location".into(), "https://other.test/v1".into());
    assert!(sent_headers(&moved).contains(&location));
    let seen = shop.service.seen();
    assert_eq!(seen.len(), 3, "the redirect was followed: {seen:?}");
    for request in seen {
        assert_eq!(request.all("x-api-key"), [KEY]);
        assert!(request.all("authorization").is_empty());
        assert_eq!(request.all("host"), [HOST]);
    }
}

#[tokio::test]
async fn names_that_lead_inside_are_never_contacted() {
    for host in ["inside.test", "mixed.test"] {
        let shop = Shop::with("bearer", host, |pki, at| Outside {
            root: Some(pki.root.clone()),
            names: HashMap::from([
                (
                    "inside.test".to_owned(),
                    vec!["10.0.0.7:443".parse().unwrap()],
                ),
                (
                    "mixed.test".to_owned(),
                    vec![at, "169.254.169.254:80".parse().unwrap()],
                ),
            ]),
            open: vec![at],
        })
        .await;
        shop.release(false).await;
        let refused = shop.call(get("/v1/refunds")).await.is(403);
        assert!(refused.body.contains("not public"), "{}", refused.body);
        assert!(shop.service.seen().is_empty());
    }
    // The stand-in itself has a private address. Without its entry it is out of reach too.
    let shop = Shop::with("bearer", HOST, |pki, at| Outside {
        root: Some(pki.root.clone()),
        names: HashMap::from([(HOST.to_owned(), vec![at])]),
        open: vec![],
    })
    .await;
    shop.release(false).await;
    shop.call(get("/v1/refunds")).await.is(403);
    assert!(shop.service.seen().is_empty());
}

#[tokio::test]
async fn only_the_real_service_gets_the_key() {
    // The same address and name, but a certificate nobody vouches for.
    let shop = Shop::with("bearer", HOST, |_, at| Outside {
        root: None,
        names: HashMap::from([(HOST.to_owned(), vec![at])]),
        open: vec![at],
    })
    .await;
    shop.release(false).await;
    let refused = shop.call(get("/v1/refunds")).await.is(503);
    assert!(
        refused.body.contains("Nothing was sent"),
        "{}",
        refused.body
    );
    assert!(shop.service.seen().is_empty());
}

#[tokio::test]
async fn the_answer_comes_without_the_key() {
    for place in [
        "bearer",
        "basic_user",
        "basic_password:user",
        "header:x-key",
    ] {
        let shop = Shop::new(place).await;
        shop.release(false).await;
        let echo = shop.call(get("/echo")).await.is(200);
        println!("{place}: {}", echo.body);
        let seen = &shop.service.seen()[0];
        let sent = match place {
            "bearer" => ("authorization", format!("Bearer {KEY}")),
            "basic_user" => (
                "authorization",
                format!("Basic {}", basic(&format!("{KEY}:"))),
            ),
            "header:x-key" => ("x-key", KEY.into()),
            _ => (
                "authorization",
                format!("Basic {}", basic(&format!("user:{KEY}"))),
            ),
        };
        assert_eq!(seen.all(sent.0), [sent.1]);
        let parts: Vec<_> = echo.body.split('|').collect();
        assert_eq!(parts.len(), 9);
        for part in &parts[..4] {
            assert_eq!(*part, "[REDACTED]", "{place}");
        }
        for part in &parts {
            assert!(part.contains("[REDACTED]"), "{place}: {part}");
            // Up to three characters at each end also belong to the neighbours.
            assert!(
                part.replace("[REDACTED]", "").len() <= 14,
                "{place}: {part}"
            );
        }
        assert!(sent_headers(&echo).contains(&("x-echo".into(), "<[REDACTED]>".into())));

        // Nobody can look for a key in an answer that is packed.
        for path in ["/gzip", "/coded"] {
            let packed = shop.call(get(path)).await.is(503);
            assert!(packed.body.contains("dropped"), "{}", packed.body);
            assert!(!packed.body.contains(KEY));
        }
    }
}

#[tokio::test]
async fn an_answer_streams_and_never_ends_early_in_silence() {
    let shop = Shop::new("bearer").await;
    shop.release(false).await;
    let mut slow = shop.open("/slow").await.into_body();
    // The service still waits here, so this is not a buffered answer.
    let first = piece(&mut slow).await.unwrap().unwrap();
    assert_eq!(first, b"first ");
    shop.service.go.notify_one();
    let rest = to_bytes(slow, usize::MAX).await.unwrap();
    assert_eq!(rest, "[REDACTED] last ");
    let short = shop.open("/short").await;
    assert_eq!(short.status(), StatusCode::OK);
    assert!(to_bytes(short.into_body(), usize::MAX).await.is_err());
}

#[tokio::test]
async fn calls_are_limited_in_number_and_time() {
    let shop = Shop::new("bearer").await;
    shop.release(false).await;
    let mut open = Vec::new();
    for _ in 0..4 {
        let reply = shop.open("/slow").await;
        assert_eq!(reply.status(), StatusCode::OK);
        open.push(reply);
    }
    let fifth = shop.call(get("/v1/refunds")).await.is(429);
    assert_eq!(fifth.json()["error"]["code"], "rate_limited");
    assert_eq!(shop.service.seen().len(), 4);
    // An answer nobody reads any more makes room.
    open.clear();
    shop.call(get("/v1/refunds")).await.is(200);

    // The end of the release ends a call that is still running, before and in the answer.
    for path in ["/slow", "/silent"] {
        sqlx::query(
            "UPDATE key_leases SET expires_at=clock_timestamp()+interval '2 seconds' WHERE workspace_id=$1",
        )
        .bind(shop.lab.ws)
        .execute(&shop.lab.pool)
        .await
        .unwrap();
        let started = std::time::Instant::now();
        let reply = shop.open(path).await;
        if path == "/slow" {
            assert!(to_bytes(reply.into_body(), usize::MAX).await.is_err());
        } else {
            assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
        }
        let took = started.elapsed();
        assert!(
            Duration::from_secs(1) < took && took < Duration::from_secs(20),
            "{path}: {took:?}"
        );
        shop.lab
            .exec("UPDATE key_leases SET state='active' WHERE workspace_id=$1")
            .await;
    }
    // Then it is over.
    shop.call(get("/v1/refunds")).await.is(403);
}

#[tokio::test]
async fn a_call_works_over_mcp_inside_the_key_tool() {
    let shop = Shop::new("bearer").await;
    shop.release(false).await;
    let (ops, failed) = shop
        .agent
        .tool_full(
            &shop.lab,
            "/mcp",
            "zack_workspace",
            json!({ "op": "ops", "input": { "name": "key.call" } }),
        )
        .await;
    assert!(!failed);
    let spec = &ops["data"]["items"][0];
    assert!(
        spec["input_schema"]["properties"]["url"].is_object(),
        "{ops}"
    );
    let mut input = get("/echo");
    let once = json!({ "op": "key.call", "input": input, "idempotency_key": "mcp-call-00000001" });
    let (value, failed) = shop
        .agent
        .tool(&shop.lab, "/mcp", "zack_key", once.clone())
        .await;
    assert!(!failed, "{value}");
    assert_eq!(value["data"]["status"], 200);
    let body = value["data"]["body"].as_str().unwrap();
    assert!(body.starts_with("[REDACTED]|") && !value.to_string().contains(KEY));
    let (value, failed) = shop.agent.tool(&shop.lab, "/mcp", "zack_key", once).await;
    assert!(failed && value["error"]["code"] == "consumed", "{value}");
    let bare = json!({ "op": "key.call", "input": input });
    let (value, failed) = shop.agent.tool(&shop.lab, "/mcp", "zack_key", bare).await;
    assert!(failed, "{value}");

    // The code surface takes it as the only write.
    input["url"] = json!("/binary");
    let write = json!({ "op": "key.call", "input": input });
    let (value, failed) = shop
        .agent
        .tool(
            &shop.lab,
            "/mcp/code",
            "apply",
            json!({ "writes": [write], "idempotency_key": "mcp-call-00000002" }),
        )
        .await;
    assert!(!failed, "{value}");
    assert_eq!(value["results"][0]["data"]["body_base64"], "//4A");
    let before = shop.service.seen().len();
    let (value, failed) = shop
        .agent
        .tool(
            &shop.lab,
            "/mcp/code",
            "apply",
            json!({ "writes": [write, write], "idempotency_key": "mcp-call-00000003" }),
        )
        .await;
    assert!(failed, "{value}");
    assert_eq!(shop.service.seen().len(), before);

    // One value of any size does not fit an agent.
    let input = get("/huge");
    let large = json!({ "op": "key.call", "input": input, "idempotency_key": "mcp-call-00000004" });
    let (value, failed) = shop.agent.tool(&shop.lab, "/mcp", "zack_key", large).await;
    assert!(failed, "{value}");
    assert!(value.to_string().contains("too large"), "{value}");
}
