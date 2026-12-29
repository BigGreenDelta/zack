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
use zack_server::outside::Outside;

mod hubspot;

const KEY: &str = "sk_live/CANARY+9948271";
const HOST: &str = "api.pay.test";

/// A certificate authority that lives as long as one test.
pub(super) struct Pki {
    pub root: Vec<u8>,
    leaf: Vec<u8>,
    key: Vec<u8>,
}
impl Pki {
    pub fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("zack-pki-{}", Id::new_v4().simple()));
        std::fs::create_dir(&dir).unwrap();
        let config = format!(
            "[req]\ndistinguished_name=dn\nprompt=no\n[dn]\nCN=Zack test\n\
             [ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\n\
             [leaf]\nbasicConstraints=critical,CA:FALSE\n\
             subjectAltName=DNS:{HOST},DNS:other.test,DNS:inside.test,DNS:mixed.test,\
             DNS:mcp.railway.com,DNS:backboard.railway.com,DNS:mcp.context7.com,\
             DNS:oauth2.googleapis.com,DNS:gmailmcp.googleapis.com,\
             DNS:www.googleapis.com,DNS:drive.google.com,DNS:docs.google.com,\
             DNS:drive.usercontent.google.com,DNS:doc-1.googleusercontent.com,\
             DNS:api.hubapi.com\n"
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
    pub fn acceptor(&self) -> TlsAcceptor {
        // Deprecated for its missing post-quantum key exchange, which a test does without.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from_pem_slice(&self.leaf).unwrap()],
                PrivateKeyDer::from_pem_slice(&self.key).unwrap(),
            )
            .unwrap();
        TlsAcceptor::from(Arc::new(config))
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
        let acceptor = pki.acceptor();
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
fn line_of(seen: &Mutex<Vec<Seen>>) -> String {
    seen.lock().unwrap().last().unwrap().line.clone()
}
/// How services and their proxies write a text into JSON, addresses and pages.
fn written(text: &str) -> Vec<String> {
    let each = |how: &dyn Fn(u8) -> String| -> String {
        let one = |b: u8| match b.is_ascii_alphanumeric() || b == b'_' {
            true => char::from(b).to_string(),
            false => how(b),
        };
        text.bytes().map(one).collect()
    };
    vec![
        text.to_owned(),
        text.replace('/', "\\/"),
        text.replace('/', "&#x2F;"),
        each(&|b| format!("%{b:02X}")),
        each(&|b| format!("%{b:02x}")),
        each(&|b| format!("\\u{b:04x}")),
        each(&|b| format!("&#{b};")),
    ]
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
    let sent = headers.clone();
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
    let head_only = line_of(seen).starts_with("HEAD ");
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
        "/long" => whole("200 OK", "", &"LONG_BODY ".repeat(2000)),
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
            // Everything it was sent, in every form, in every place that an answer has.
            let sent = sent
                .iter()
                .find(|(n, _)| n == "authorization" || n == "x-key");
            let sent = &sent.unwrap().1;
            let word = sent.rsplit(' ').next().unwrap();
            let bare = word.trim_end_matches('=');
            let mut forms = written(KEY);
            forms.extend(written(word));
            forms.extend(written(bare));
            forms.push(bare.replace('+', "-").replace('/', "_"));
            forms.push(basic(&format!("x{KEY}")));
            forms.push(basic(&format!("xx{KEY}yy")));
            let name = &written(KEY)[3];
            let head = format!(
                "HTTP/1.1 200 {KEY} {word}\r\ntransfer-encoding: chunked\r\ntrailer: x-end\r\n\
                 x-{name}: 1\r\nx-{}: 1\r\nx-echo: <{KEY}>\r\nx-all: {}\r\n\r\n",
                written(word)[3],
                forms.join("|")
            );
            tls.write_all(head.as_bytes()).await?;
            let body = forms.join("|");
            let mut rest = body.as_bytes();
            // Every form falls apart somewhere else.
            for size in [1, 2, 3, 5, 7, 11].into_iter().cycle() {
                let (piece, more) = rest.split_at(rest.len().min(size));
                tls.write_all(format!("{:x}\r\n", piece.len()).as_bytes())
                    .await?;
                tls.write_all(piece).await?;
                tls.write_all(b"\r\n").await?;
                tls.flush().await?;
                rest = more;
                if rest.is_empty() {
                    break;
                }
            }
            format!("0\r\nx-end: {KEY}\r\n\r\n")
        }
        "/headers" => {
            let quotes = "\"".repeat(200);
            let many: String = (0..40).map(|n| format!("x-{n}: {quotes}\r\n")).collect();
            whole("200 OK", &format!("x-first: 1\r\n{many}x-last: 1\r\n"), "")
        }
        "/flood" => {
            let head = b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";
            tls.write_all(head).await?;
            let piece = format!("4000\r\n{}\r\n", "x".repeat(0x4000));
            while tls.write_all(piece.as_bytes()).await.is_ok() {}
            seen.lock().unwrap().push(Seen {
                line: "closed".into(),
                headers: vec![],
                body: String::new(),
            });
            return Ok(());
        }
        _ => whole("404 Not Found", "", "nothing here"),
    };
    let end = match reply.find("\r\n\r\n") {
        Some(at) if head_only => at + 4,
        _ => reply.len(),
    };
    tls.write_all(&reply.as_bytes()[..end]).await?;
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
        lab.browser_op(&cookie, "key.collection", &collection)
            .await
            .is(200);
        let (place, with) = place.split_once(':').unwrap_or((place, ""));
        let used = [("host", host), ("place", place), ("with", with)];
        save(&lab, &cookie, "pay/KEY", &used).await.is(303);
        let key = json!({ "ref": "pay/KEY", "version": "1" });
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
        self.release_all(std::slice::from_ref(&self.key), show)
            .await
    }
    async fn release_all(&self, refs: &[Value], show: bool) -> (Value, String) {
        self.release_to(&self.agent, refs, show).await
    }
    async fn release_to(&self, to: &Device, refs: &[Value], show: bool) -> (Value, String) {
        let mut ask = json!({ "refs": refs, "minutes": 30, "reason": "Refund an order",
            "target": { "actor": to.text("actor_id"), "connection": to.text("connection_id") } });
        if show {
            ask["show"] = json!(true);
        }
        let idem = format!("shop-request-{}", Id::new_v4());
        let batch = to.op(&self.lab, "key.request", ask, &idem).await;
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
        let request = self.signed("/api/v1/key/call", &input, idem);
        self.lab.send(request).await
    }
    /// The answer before its body has arrived.
    async fn open(&self, path: &str) -> axum::response::Response {
        let idem = format!("open-{}", Id::new_v4());
        let request = self.signed("/api/v1/key/call", &get(path), &idem);
        self.lab.router.clone().oneshot(request).await.unwrap()
    }
    fn signed(&self, path: &str, body: &Value, idem: &str) -> Request<Body> {
        let (body, token) = (body.to_string(), self.agent.text("access_token"));
        let mut request = Request::post(path)
            .header(header::AUTHORIZATION, self.agent.bearer())
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("idempotency-key", idem);
        for (name, value) in prove(&self.agent.key, "POST", path, body.as_bytes(), token) {
            request = request.header(name, value);
        }
        request.body(Body::from(body)).unwrap()
    }
    /// One tool call that the installation signed.
    async fn tool(&self, path: &str, name: &str, arguments: Value) -> (Value, bool) {
        let call = tool_call(name, arguments);
        let reply = self
            .lab
            .send(self.signed(path, &call, "tool-000000000000001"))
            .await;
        tool_result(&reply.is(200))
    }
    /// Until the seats of answers that nobody reads any more are free.
    async fn call_when_free(&self) -> Res {
        for _ in 0..200 {
            let reply = self.call(get("/v1/refunds")).await;
            if reply.status != 429 {
                return reply;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the seats stay taken");
    }
    async fn lease(&self) -> Value {
        let list = self
            .app
            .op(&self.lab, "key.list", json!({}), "shop-list-00000001")
            .await;
        list.is(200).json()["data"]["items"][0]["leases"][0].take()
    }
}
/// Fills in the page where a person stores a key, with the folded part.
async fn save(lab: &Lab, cookie: &str, key: &str, more: &[(&str, &str)]) -> Res {
    let csrf = lab.get("/keys", cookie).await.is(200).hidden("csrf");
    let (collection, name) = key.split_once('/').unwrap();
    let mut fields = vec![
        ("csrf", csrf.as_str()),
        ("action", "save"),
        ("collection", collection),
        ("name", name),
        ("value", KEY),
    ];
    fields.retain(|(name, _)| more.iter().all(|(other, _)| other != name));
    fields.extend(more);
    lab.submit("/keys", cookie, &fields).await
}
fn tool_call(name: &str, arguments: Value) -> Value {
    let params = json!({ "name": name, "arguments": arguments });
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params })
}
fn tool_result(reply: &Res) -> (Value, bool) {
    let result = reply.json()["result"].take();
    let text = result["content"][0]["text"].as_str().unwrap();
    let failed = result["isError"].as_bool().unwrap();
    (serde_json::from_str(text).unwrap(), failed)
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
    let says = "Codex can call api.pay.test without seeing the key.";
    assert_eq!(batch["says"], json!([says]));
    assert!(page.contains(says), "{page}");
    assert!(!page.contains("receives"));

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
    let short = shop.call_as(input.clone(), "short").await.is(400);
    assert!(short.body.contains("idempotency key"), "{}", short.body);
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
    assert!(page.contains("Codex receives the key."), "{page}");
    assert!(!page.contains("without seeing"), "{page}");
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
        let mut echo = shop.open("/echo").await;
        let headers = echo.headers().clone();
        let mut body = vec![];
        // Nothing but data, so no trailer goes on.
        while let Some(piece) = piece(echo.body_mut()).await {
            let piece = piece.unwrap();
            assert!(!piece.is_empty(), "a trailer");
            body.extend(piece);
        }
        let echo = Res {
            status: echo.status(),
            headers,
            body: String::from_utf8(body).unwrap(),
        };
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
        let clean = |text: &str| {
            let parts: Vec<_> = text.split('|').collect();
            assert_eq!(parts.len(), 24, "{place}: {text}");
            for part in &parts[..7] {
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
        };
        clean(&echo.body);
        let headers = sent_headers(&echo);
        clean(&headers.iter().find(|(name, _)| name == "x-all").unwrap().1);
        assert!(headers.contains(&("x-echo".into(), "<[REDACTED]>".into())));
        let names = headers.iter().filter(|(_, value)| value == "1");
        let names: Vec<_> = names.map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["x-[REDACTED]"; 2], "{place}");
        // The words after the status number go nowhere.
        assert_eq!(echo.header("x-zack-status"), "200");
        // The other way out.
        let input = json!({ "op": "key.call", "input": get("/echo"), "idempotency_key": "mcp-echo-00000001" });
        let (whole, failed) = shop.tool("/mcp", "zack_write", input).await;
        assert!(!failed, "{whole}");
        clean(whole["data"]["body"].as_str().unwrap());
        assert_eq!(whole["data"]["headers"], json!(headers));

        // Nobody can look for a key in an answer that is packed.
        for path in ["/gzip", "/coded"] {
            let packed = shop.call(get(path)).await.is(503);
            assert!(packed.body.contains("dropped"), "{}", packed.body);
            assert!(!packed.body.contains(KEY));
        }
        // Without a body there is nothing to look for.
        let mut head = get("/gzip");
        head["method"] = json!("HEAD");
        let head = shop.call(head).await.is(200);
        assert_eq!(head.body, "");
        assert!(sent_headers(&head).contains(&("content-encoding".into(), "gzip".into())));
        // As sent, and what is small enough stays.
        let many = shop.call(get("/headers")).await.is(200);
        assert!(many.header("x-zack-headers").len() <= 4096);
        let kept = sent_headers(&many);
        assert!(kept.len() > 4 && kept.contains(&("x-last".into(), "1".into())));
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
    shop.call_when_free().await.is(200);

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

/// The answers stay open and are not read, as a client that hangs would do it.
#[tokio::test]
async fn an_answer_nobody_reads_ends_in_time() {
    let shop = &Shop::new("bearer").await;
    shop.release(false).await;
    let until = |time: &str| {
        let sql = format!(
            "UPDATE key_leases SET state='active',expires_at=clock_timestamp()+interval '{time}' WHERE workspace_id=$1"
        );
        async move { shop.lab.exec(&sql).await }
    };
    until("6 seconds").await;
    let mut open = Vec::new();
    for _ in 0..4 {
        let reply = shop.open("/flood").await;
        assert_eq!(reply.status(), StatusCode::OK);
        open.push(reply);
    }
    let closed = || {
        let seen = shop.service.seen();
        seen.iter().filter(|s| s.line == "closed").count()
    };
    assert_eq!(closed(), 0);
    shop.call(get("/v1/refunds")).await.is(429);
    for _ in 0..400 {
        if closed() == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(closed(), 4, "the service is still connected");
    until("10 minutes").await;
    shop.call_when_free().await.is(200);
    // Whoever reads on learns that this is not the end of the answer.
    for reply in open {
        assert!(to_bytes(reply.into_body(), usize::MAX).await.is_err());
    }
}

/// One rule for receiving a key and for using it, at every door.
#[tokio::test]
async fn only_the_installation_itself_uses_a_key() {
    let shop = Shop::new("bearer").await;
    shop.release(false).await;
    let v1 = shop.lab.v1_token(shop.agent.id("actor_id")).await;
    let copied = shop.agent.text("access_token");
    let input = get("/v1/refunds");
    let redeem = json!({ "refs": [shop.key], "leases": [shop.lease().await["id"]] });
    let tool = json!({ "op": "key.call", "input": input, "idempotency_key": "stolen-call-000001" });
    let kind = "application/json";
    let send = async |path: &str, kind: &str, body: &Value, who: (&str, &str)| {
        let request = Request::post(path)
            .header(who.0, who.1)
            .header(header::CONTENT_TYPE, kind)
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("idempotency-key", format!("stolen-{}", Id::new_v4()));
        let request = request.body(Body::from(body.to_string())).unwrap();
        shop.lab.send(request).await
    };
    for token in [v1.as_str(), copied] {
        let bearer = format!("Bearer {token}");
        let who = ("authorization", bearer.as_str());
        for (path, body) in [
            ("/api/v1/key/call", &input),
            ("/api/v1/op/key.redeem", &redeem),
        ] {
            let refused = send(path, kind, body, who).await.is(403);
            assert!(refused.body.contains("installation proof"), "{path}");
        }
        let call = tool_call("zack_write", tool.clone());
        let (value, failed) = tool_result(&send("/mcp", kind, &call, who).await.is(200));
        assert!(failed, "{value}");
        assert_eq!(value["error"]["code"], "forbidden");
    }
    let page = Request::post("/api/v1/key/call")
        .header(header::COOKIE, &shop.cookie)
        .header(header::ORIGIN, ORIGIN)
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, kind)
        .header("idempotency-key", "stolen-by-a-page-01")
        .body(Body::from(input.to_string()));
    let refused = shop.lab.send(page.unwrap()).await.is(403);
    assert!(refused.body.contains("installation proof"));
    // A page of somebody else can send this without asking, so it is no way in.
    let bearer = shop.agent.bearer();
    let plain = send(
        "/api/v1/key/call",
        "text/plain",
        &input,
        ("authorization", &bearer),
    );
    plain.await.is(415);
    assert!(shop.service.seen().is_empty());
    shop.call(input.clone()).await.is(200);
}

#[tokio::test]
async fn zack_never_calls_itself() {
    let mut shop = Shop::new("bearer").await;
    shop.release(false).await;
    let mut core = Core::new(shop.lab.core.pool.clone(), Some(root()));
    core.public_origin = format!("https://{HOST}");
    core.dev_mode = true;
    shop.lab = shop.lab.restarted(core, ServerConfig::default());
    let refused = shop.call(get("/api/v1/sync")).await.is(403);
    assert!(refused.body.contains("Zack itself"), "{}", refused.body);
    let calls = "SELECT count(*) FROM key_calls WHERE workspace_id=$1";
    assert_eq!(shop.lab.count(calls).await, 0);
}

/// A person stores a key in the browser only, so the page has to know hosts.
#[tokio::test]
async fn the_page_says_where_a_key_may_be_used() {
    let shop = Shop::new("header:X-Api-Key").await;
    let (lab, cookie) = (&shop.lab, shop.cookie.as_str());
    let page = lab.get("/keys", cookie).await.is(200);
    check_page("add a key", &page);
    // Folded away until somebody wants it.
    assert!(page.body.contains("<details><summary>Where may it be used"));
    let used = async |name: &str| {
        let input = json!({ "ref": format!("pay/{name}") });
        let meta = shop
            .agent
            .op(lab, "key.get", input, "read-000000000000001")
            .await
            .is(200);
        meta.json()["data"]["use"].take()
    };
    let stored = json!({ "host": HOST, "place": "header:x-api-key" });
    assert_eq!(used("KEY").await, stored);
    for (more, why) in [
        (&[("host", "10.0.0.7")][..], "Enter a host"),
        (&[("host", HOST), ("place", "header")], "Enter a host"),
        (
            &[("host", HOST), ("place", "header"), ("with", "Host")],
            "Enter a host",
        ),
        (&[("place", "header"), ("with", "x-key")], "Enter a host"),
        (&[("place", "basic_user")], "Enter a host"),
        (&[("host", HOST), ("value", "short")], "8 to 4096"),
    ] {
        let refused = save(lab, cookie, "pay/OTHER", more).await.is(400);
        assert!(refused.body.contains(why), "{more:?}: {}", refused.body);
        assert!(refused.body.contains("<details open>"));
        assert!(!refused.body.contains(KEY));
    }
    // A copied address is fine, and nothing at all is a key like any other.
    let copied = [("host", " https://API.pay.test/ "), ("place", "basic_user")];
    save(lab, cookie, "pay/OTHER", &copied).await.is(303);
    let basic = json!({ "host": HOST, "place": "basic_user" });
    assert_eq!(used("OTHER").await, basic);
    save(lab, cookie, "pay/PLAIN", &[]).await.is(303);
    assert_eq!(used("PLAIN").await, Value::Null);
    // Replacing the value does not open the key.
    save(lab, cookie, "pay/KEY", &[("rev", "1")]).await.is(303);
    assert_eq!(used("KEY").await, stored);
    // Without a host Zack cannot call, and it names the place where a person can change that.
    let plain = json!({ "ref": "pay/PLAIN", "method": "GET", "url": "/" });
    let refused = shop.call(plain).await.is(400);
    let there = format!("{ORIGIN}/keys");
    assert!(refused.body.contains(&there), "{}", refused.body);
}

/// Two keys with one name, and only one of them goes to the agent.
#[tokio::test]
async fn each_key_on_a_card_says_one_thing() {
    let shop = Shop::new("bearer").await;
    let owner: Id =
        sqlx::query_scalar("SELECT owner_id FROM key_collections WHERE workspace_id=$1")
            .bind(shop.lab.ws)
            .fetch_one(&shop.lab.pool)
            .await
            .unwrap();
    let collection = json!({ "id": Id::new_v4(), "expected": "0", "slug": "ops", "purpose": "",
        "visible_to": [shop.agent.text("actor_id")], "writers": [], "approvers": [owner] });
    let made = shop
        .lab
        .browser_op(&shop.cookie, "key.collection", &collection);
    made.await.is(200);
    save(&shop.lab, &shop.cookie, "ops/KEY", &[]).await.is(303);
    let refs = [
        json!({ "ref": "ops/KEY", "version": "1" }),
        shop.key.clone(),
    ];
    let (batch, page) = shop.release_all(&refs, false).await;
    let (gets, calls) = (
        "Codex receives the key.",
        "Codex can call api.pay.test without seeing the key.",
    );
    assert_eq!(batch["says"], json!([gets, calls]));
    for (collection, says) in [("ops", gets), ("pay", calls)] {
        let row = format!(
            "<span class=\"fine\">{collection}</span><code>KEY</code><small>{says}</small>"
        );
        assert!(page.contains(&row), "{page}");
    }
}

/// A CLI from before this refuses answers with fields it does not know.
#[tokio::test]
async fn an_older_cli_gets_the_answers_it_knows() {
    let shop = Shop::new("bearer").await;
    shop.release(false).await;
    shop.call(get("/v1/refunds")).await.is(200);
    let path = "/api/v1/op/key.list";
    let old = shop
        .lab
        .send(shop.signed(path, &json!({}), "read-000000000000001"))
        .await;
    let old = old.is(200).json()["data"]["items"][0].take();
    let new = shop
        .agent
        .op(&shop.lab, "key.list", json!({}), "read-000000000000001")
        .await;
    let new = new.is(200).json()["data"]["items"][0].take();
    assert_eq!(new["leases"][0]["calls"]["count"], 1);
    assert_eq!(new["keys"][0]["use"]["host"], HOST);
    let fields = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(fields(&old["keys"][0]), ["key_ref", "updated_at"]);
    assert!(!fields(&old["leases"][0]).contains(&"calls".to_owned()));
    assert_eq!(old["leases"][0]["id"], new["leases"][0]["id"]);
    // `zack wake` and the daemon read the release here, and stop at a field they do not know.
    let (path, since) = (
        "/api/v1/op/request.wait",
        json!({ "since": "0", "seconds": 0 }),
    );
    let wait = shop.signed(path, &since, "read-000000000000001");
    let old = shop.lab.send(wait).await.is(200);
    let new = shop
        .agent
        .op(&shop.lab, "request.wait", since, "read-000000000000001");
    let new = new.await.is(200);
    for (page, says) in [(&old, false), (&new, true)] {
        let page = page.json();
        let mut items = page["data"]["items"].as_array().unwrap().iter();
        let batch = items.find_map(|s| s["outcome"]["batch"].as_object());
        assert_eq!(
            batch.expect("a release").contains_key("says"),
            says,
            "{page}"
        );
    }
}

#[tokio::test]
async fn a_call_works_over_mcp() {
    let shop = Shop::new("bearer").await;
    shop.release(false).await;
    let (ops, failed) = shop
        .agent
        .tool_full(
            &shop.lab,
            "/mcp",
            "zack_read",
            json!({ "op": "ops", "input": { "name": "key.call" } }),
        )
        .await;
    assert!(!failed);
    let fields = &ops["data"]["input"]["properties"];
    assert!(fields["url"].is_object(), "{ops}");
    let mut input = get("/echo");
    let once = json!({ "op": "key.call", "input": input, "idempotency_key": "mcp-call-00000001" });
    let (value, failed) = shop.tool("/mcp", "zack_write", once.clone()).await;
    assert!(!failed, "{value}");
    assert_eq!(value["data"]["status"], 200);
    let body = value["data"]["body"].as_str().unwrap();
    assert!(body.starts_with("[REDACTED]|") && !value.to_string().contains(KEY));
    let (value, failed) = shop.tool("/mcp", "zack_write", once).await;
    assert!(failed && value["error"]["code"] == "consumed", "{value}");
    let bare = json!({ "op": "key.call", "input": input });
    let (value, failed) = shop.tool("/mcp", "zack_write", bare).await;
    assert!(failed, "{value}");
    // Whoever allows the reading tool for good allows no call with it.
    let read = json!({ "op": "key.call", "input": input });
    let before = shop.service.seen().len();
    let (value, failed) = shop.tool("/mcp", "zack_read", read).await;
    assert!(
        failed && value.to_string().contains("zack_write"),
        "{value}"
    );
    assert_eq!(shop.service.seen().len(), before);

    // What is no text arrives as base64.
    input["url"] = json!("/binary");
    let binary =
        json!({ "op": "key.call", "input": input, "idempotency_key": "mcp-call-00000002" });
    let (value, failed) = shop.tool("/mcp", "zack_write", binary).await;
    assert!(!failed, "{value}");
    assert_eq!(value["data"]["body_base64"], "//4A");

    // What is too long to be sent at once waits, and goes when somebody takes the key back.
    let long =
        json!({ "op": "key.call", "input": get("/long"), "idempotency_key": "mcp-call-00000004" });
    let (kept, failed) = shop.tool("/mcp", "zack_write", long).await;
    assert!(!failed, "{kept}");
    let uri = json!({ "uri": kept["file"].as_str().expect("a kept answer") });
    let read = async || {
        let read = shop
            .agent
            .rpc(&shop.lab, "/mcp", "resources/read", uri.clone());
        read.await.to_string().contains("LONG_BODY")
    };
    assert!(read().await);

    // One value of any size does not fit an agent.
    let input = get("/huge");
    let large = json!({ "op": "key.call", "input": input, "idempotency_key": "mcp-call-00000003" });
    let (value, failed) = shop.tool("/mcp", "zack_write", large).await;
    assert!(failed, "{value}");
    assert!(value.to_string().contains("too large"), "{value}");

    let lease = shop.lease().await;
    let end = json!({ "id": lease["id"], "expected": lease["rev"] });
    shop.app
        .op(&shop.lab, "key.revoke", end, "takes-the-key-back-1")
        .await
        .is(200);
    assert!(!read().await, "the answer is still read");
}
