//! `web.search`, `web.read` and `web.browse` through the real router and Postgres, against a stand-in for
//! Sonde that writes down what it gets.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{io::Write, sync::Mutex};
use tokio::{net::TcpListener, sync::Notify};
use zack_proto::{UNTRUSTED, WebAccess, ops_for_agents, tools_list, web_operation};

const TOKEN: &str = "CANARY-sonde-token-81";
const WORDS: &str = "CANARY words of a search 4471";
const PAGE: &str = "CANARY words of a page 9035";

/// A picture with nothing in it but its first bytes and a word.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nCANARY words of a picture 2210";

#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
    token: String,
    body: Value,
}
#[derive(Clone, Default)]
struct Sonde {
    seen: Arc<Mutex<Vec<Seen>>>,
    /// Lets `https://slow.test/` finish.
    go: Arc<Notify>,
}
impl Sonde {
    async fn start() -> (Self, String) {
        let sonde = Self::default();
        let state = sonde.clone();
        let router = Router::new().fallback(move |request: Request<Body>| {
            let sonde = state.clone();
            async move { sonde.answer(request).await }
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        (sonde, url)
    }
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
    async fn answer(&self, request: Request<Body>) -> (StatusCode, String) {
        let (parts, body) = request.into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        self.seen.lock().unwrap().push(Seen {
            method: parts.method.to_string(),
            path: parts.uri.path().into(),
            token: parts.headers["authorization"].to_str().unwrap().into(),
            body: body.clone(),
        });
        let fail = |status: u16, code: &str, message: &str| {
            let error = json!({ "error": { "code": code, "message": message, "fix": null, "retryable": false } });
            (StatusCode::from_u16(status).unwrap(), error.to_string())
        };
        if parts.uri.path() == "/api/search" {
            if body["query"] == "nobody answers" {
                return fail(502, "upstream_failed", "bing: blocked; yahoo: timeout");
            }
            let found = json!({ "query": body["query"], "engines_used": ["yahoo"], "response_time_ms": 3,
                "engines_failed": [{ "engine": "bing", "error": { "code": "upstream_failed", "message": "x" } }],
                "results": [{ "title": "Axum", "url": "https://docs.rs/axum", "snippet": PAGE, "score": 1.0,
                    "engine": "yahoo", "published_date": "2026-12-01" }] });
            return (StatusCode::OK, found.to_string());
        }
        if let Some(rest) = parts.uri.path().strip_prefix("/api/sessions") {
            if rest.is_empty() {
                let made = format!("sess_CANARY{}", self.seen().len());
                return (
                    StatusCode::OK,
                    json!({ "id": made, "cdp_ws_url": "ws://CANARY-way" }).to_string(),
                );
            }
            if parts.method == "DELETE" {
                return (StatusCode::OK, "{}".into());
            }
            let page = |url: &str, text: &str, changes: Value| {
                let picture = STANDARD.encode(PNG);
                let page = json!({ "url": url, "title": "A page", "text": text, "elements": [],
                    "screenshot_png_base64": picture, "eval_result": null, "changes": changes,
                    "dialogs": [{ "kind": "alert", "message": "one\ntwo", "accepted": false }] });
                (StatusCode::OK, page.to_string())
            };
            let inside = "sonde egress: egress_blocked: private address refused";
            return match (body["url"].as_str(), body["ref"].as_str()) {
                (Some("https://slow.test/"), _) => {
                    self.go.notified().await;
                    page("https://slow.test/", PAGE, Value::Null)
                }
                (Some("https://gone.test/"), _) => fail(502, "connect_failed", "x"),
                (Some("https://leads-inside.test/"), _) => {
                    page("http://10.0.0.1/x", inside, Value::Null)
                }
                // The name is public, so only Sonde knows where it leads.
                (Some("https://named-inside.test/"), _) => {
                    page("https://named-inside.test/", inside, Value::Null)
                }
                (Some(url), _) => page(url, &format!("{PAGE} [e1 button \"Go\"]"), Value::Null),
                (_, Some("e8")) => page("https://example.com:8443/", PAGE, Value::Null),
                (_, Some("e9")) => fail(404, "not_found", "element `e9` does not exist"),
                (_, Some(_)) => page("https://shop.test/a", PAGE, json!("+Thanks")),
                _ => page("https://shop.test/a", PAGE, json!("")),
            };
        }
        let url = body["url"].as_str().unwrap();
        let text = match url {
            "https://inside.test/" => return fail(403, "egress_blocked", "db is 172.18.0.2"),
            "https://wrong-token.test/" => return fail(401, "unauthorized", "wrong API token"),
            "https://broken.test/" => return (StatusCode::BAD_GATEWAY, PAGE.into()),
            "https://slow.test/" => {
                self.go.notified().await;
                PAGE.into()
            }
            "https://large.test/" => format!("{PAGE}\n").repeat(1_000),
            _ => PAGE.into(),
        };
        let read = json!({ "page": { "url": url, "final_url": url, "title": "A page", "markdown": text,
                "metadata": { "og:title": "x" } }, "status": 200, "rendered": false, "elapsed_ms": 5,
            "challenge": { "kind": "none", "confidence": 0.0 } });
        (StatusCode::OK, read.to_string())
    }
}

/// Everything this process logs, as an operator who looks for a mistake would see it.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);
impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

async fn with_web(lab: &Lab, url: &str) -> Lab {
    with_a(lab, url, false).await
}
async fn with_a(lab: &Lab, url: &str, browser: bool) -> Lab {
    let mut core = Core::new(lab.core.pool.clone(), Some(root()));
    core.public_origin = ORIGIN.into();
    core.dev_mode = true;
    let config = ServerConfig {
        web_url: Some(url.into()),
        web_token: Some(TOKEN.into()),
        web_browser: browser,
        ..ServerConfig::default()
    };
    lab.restarted(core, config)
}
fn read(op: &str, input: Value) -> Value {
    json!({ "op": op, "input": input })
}

#[tokio::test]
async fn without_an_address_nobody_hears_of_the_web() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let list = agent.rpc(&lab, "/mcp", "tools/list", json!({})).await;
    assert!(!list.to_string().contains("web."), "{list}");
    for input in [json!({}), json!({ "kind": "read" })] {
        let (names, _) = agent
            .tool(&lab, "/mcp", "zack_read", read("ops", input))
            .await;
        assert!(!names.to_string().contains("web."), "{names}");
    }
    let named = read("ops", json!({ "name": "web.search" }));
    assert!(agent.tool(&lab, "/mcp", "zack_read", named).await.1);
    let ops = agent.read(&lab, "/api/v1/ops?limit=100").await.is(200);
    assert!(!ops.body.contains("web."));
    assert_eq!(
        lab.get("/api/health", "").await.json()["meta"]["web"],
        false
    );
    // Whoever knows the name learns who can turn it on.
    let search = read("web.search", json!({ "query": "axum" }));
    let (value, failed) = agent.tool(&lab, "/mcp", "zack_read", search).await;
    assert!(
        failed && value.to_string().contains("ZACK_WEB_URL"),
        "{value}"
    );
    let search = read("web.search", json!({ "query": "axum" }));
    let (value, _) = agent.tool(&lab, "/mcp", "zack_write", search).await;
    assert!(value.to_string().contains("not an operation"), "{value}");
}

#[tokio::test]
async fn one_agent_has_a_share_of_every_minute() {
    let (sonde, url) = Sonde::start().await;
    let lab = Lab::new().await;
    let lab = with_web(&lab, &url).await;
    let (_, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let input = || json!({ "query": "a" });
    for _ in 0..60 {
        let reply = agent.op(&lab, "web.search", input(), "read-000000000000001");
        reply.await.is(200);
    }
    // Both operations and both ways in count together.
    let page = json!({ "url": "https://example.com/" });
    let reply = agent.op(&lab, "web.read", page, "read-000000000000001");
    reply.await.is(429);
    let search = read("web.search", input());
    let (value, _) = agent.tool(&lab, "/mcp", "zack_read", search).await;
    assert_eq!(value["error"]["code"], "rate_limited", "{value}");
    assert_eq!(sonde.seen().len(), 60);
    let other = lab.connect(&cookie, "Claude", "zack-cli").await;
    let reply = other.op(&lab, "web.search", input(), "read-000000000000001");
    reply.await.is(200);
}

#[tokio::test]
async fn only_who_may_read_reaches_the_web() {
    let (sonde, url) = Sonde::start().await;
    let lab = Lab::new().await;
    let lab = with_web(&lab, &url).await;
    let (_, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    for (scopes, status) in [("{write,keys}", 403), ("{read}", 200)] {
        sqlx::query("UPDATE connections SET scopes=$2::text[] WHERE workspace_id=$1 AND client_id='zack-cli'")
            .bind(lab.ws)
            .bind(scopes)
            .execute(&lab.pool)
            .await
            .unwrap();
        for (op, input) in [
            ("web.search", json!({ "query": "a" })),
            ("web.read", json!({ "url": "https://example.com/" })),
        ] {
            let reply = agent.op(&lab, op, input, "read-000000000000001").await;
            assert_eq!(reply.status, status, "{op} with {scopes}: {}", reply.body);
        }
        assert_eq!(sonde.seen().len(), if status == 200 { 2 } else { 0 });
    }
}

#[tokio::test]
async fn an_agent_searches_and_reads_the_web() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    let _log = tracing::subscriber::set_default(subscriber);
    let (sonde, url) = Sonde::start().await;
    let lab = Lab::new().await;
    let lab = with_web(&lab, &url).await;
    let (_, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;

    // Two words more in the list, and everything else as it is.
    let list = agent.mcp(
        &lab,
        "/mcp",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    );
    let list = list.await.is(200).body;
    assert!(list.contains(&*tools_list(WebAccess::Reads)), "{list}");
    let (names, _) = agent
        .tool(&lab, "/mcp", "zack_read", read("ops", json!({})))
        .await;
    assert!(
        names.to_string().contains(r#""web.search","web.read"]"#),
        "{names}"
    );
    let ops = agent
        .read(&lab, "/api/v1/ops?name=web.read")
        .await
        .is(200)
        .json();
    assert_eq!(
        ops["data"]["items"][0]["input_schema"],
        json!(web_operation("web.read").unwrap().input(false))
    );
    assert_eq!(lab.get("/api/health", "").await.json()["meta"]["web"], true);
    for name in ["web.search", "web.read"] {
        let ask = serde_json::from_value(json!({ "name": name })).unwrap();
        let told = ops_for_agents(&ask, WebAccess::Reads).unwrap().to_string();
        assert!(told.len() < 1_600, "{} bytes: {told}", told.len());
    }

    // Zack writes the request itself, with its own token.
    let input = json!({ "query": WORDS, "limit": 3, "domains": ["docs.rs"], "time_range": "month", "topic": "news" });
    let (value, failed) = agent
        .tool(&lab, "/mcp", "zack_read", read("web.search", input))
        .await;
    assert!(!failed, "{value}");
    let text = value["data"]["text"].as_str().unwrap();
    assert_eq!(
        text,
        format!(
            "{UNTRUSTED}\nSearch engines that failed: bing (upstream_failed)\n\n1. Axum\nhttps://docs.rs/axum\n2026-12-01\n{PAGE}\n"
        )
    );
    let seen = sonde.seen();
    assert_eq!((&*seen[0].path, seen.len()), ("/api/search", 1));
    assert_eq!(seen[0].token, format!("Bearer {TOKEN}"));
    assert_eq!(
        seen[0].body,
        json!({ "query": WORDS, "max_results": 3, "include_domains": ["docs.rs"], "time_range": "month", "topic": "news" })
    );
    let page = format!("https://example.com/a?q={}", WORDS.replace(' ', "+"));
    let input = json!({ "url": page });
    let reply = agent
        .op(&lab, "web.read", input, "read-000000000000001")
        .await
        .is(200)
        .json();
    let reads = web_operation("web.read").unwrap();
    assert!((reads.accepts_reply)(&reply), "{reply}");
    let text = reply["data"]["text"].as_str().unwrap();
    assert_eq!(
        text,
        format!("{UNTRUSTED}\nAddress: {page}\nTitle: A page\n\n{PAGE}")
    );
    let sent = sonde.seen().pop().unwrap();
    assert_eq!(sent.path, "/api/scrape");
    assert_eq!(
        sent.body,
        json!({ "url": page, "timeout_ms": 45_000, "store_in_cache": false })
    );

    // What Sonde could do beyond that, nobody can ask for.
    let before = sonde.seen().len();
    for (op, input) in [
        ("web.search", json!({ "query": "a", "engines": ["bing"] })),
        ("web.search", json!({ "query": " " })),
        ("web.search", json!(["a"])),
        (
            "web.read",
            json!({ "url": "https://a.test/", "proxy": "http://b.test" }),
        ),
        (
            "web.read",
            json!({ "url": "https://a.test/", "headers": [["Cookie", "x"]] }),
        ),
        (
            "web.read",
            json!({ "url": "https://a.test/", "solve_challenges": true }),
        ),
        ("web.read", json!({ "url": "file:///etc/passwd" })),
        ("web.read", json!({ "url": "https://user:word@a.test/" })),
    ] {
        let (value, failed) = agent
            .tool(&lab, "/mcp", "zack_read", read(op, input.clone()))
            .await;
        assert!(
            failed && value["error"]["code"] == "invalid_input",
            "{input}: {value}"
        );
        agent
            .op(&lab, op, input, "read-000000000000002")
            .await
            .is(400);
    }
    let wrong = read("web.search", json!({ "query": "a" }));
    let (value, failed) = agent.tool(&lab, "/mcp", "zack_write", wrong).await;
    assert!(failed && value.to_string().contains("zack_read"), "{value}");
    assert_eq!(sonde.seen().len(), before);

    // A long page does not fill the agent. It is one read away, and still marked.
    let large = read("web.read", json!({ "url": "https://large.test/" }));
    let (short, _) = agent.tool(&lab, "/mcp", "zack_read", large.clone()).await;
    assert!(
        short["file"].is_string() && short.to_string().len() < INLINE_LIMIT,
        "{short}"
    );
    assert!(
        short["preview_rows"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with(UNTRUSTED)
    );
    let (full, _) = agent.tool_full(&lab, "/mcp", "zack_read", large).await;
    let text = full["data"]["text"].as_str().unwrap();
    assert!(text.starts_with(UNTRUSTED) && text.matches(PAGE).count() == 1_000);

    // Why it did not work, without what only the operator should see.
    for (op, input, code, words) in [
        (
            "web.read",
            json!({ "url": "https://inside.test/" }),
            "forbidden",
            "public web",
        ),
        (
            "web.read",
            json!({ "url": "https://wrong-token.test/" }),
            "unavailable",
            "runs the server",
        ),
        (
            "web.read",
            json!({ "url": "https://broken.test/" }),
            "unavailable",
            "runs the server",
        ),
        (
            "web.search",
            json!({ "query": "nobody answers" }),
            "unavailable",
            "No search engine answered.",
        ),
    ] {
        let (value, failed) = agent.tool(&lab, "/mcp", "zack_read", read(op, input)).await;
        let said = value.to_string();
        assert!(
            failed && value["error"]["code"] == code && said.contains(words),
            "{said}"
        );
        assert!(
            !["172.18", "CANARY", "yahoo"]
                .iter()
                .any(|w| said.contains(w)),
            "{said}"
        );
    }

    // Sonde does not even hear of an address that is not on the public web.
    let before = sonde.seen().len();
    for url in [
        "http://db:5432",
        "http://10.0.0.1/",
        "https://example.com:8443/",
    ] {
        let input = read("web.read", json!({ "url": url }));
        let (value, _) = agent.tool(&lab, "/mcp", "zack_read", input).await;
        assert_eq!(value["error"]["code"], "forbidden", "{url}: {value}");
    }
    assert_eq!(sonde.seen().len(), before);

    // Neither the log nor a table has the words, the page, the rest of an address or the token.
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(
        log.contains("web.read") && log.contains("example.com") && log.contains("egress_blocked"),
        "{log}"
    );
    assert!(!log.contains("CANARY"), "{log}");
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT tablename::text FROM pg_tables WHERE schemaname='public'")
            .fetch_all(&lab.pool)
            .await
            .unwrap();
    assert!(tables.len() > 20);
    for table in tables {
        let sql = format!(
            "SELECT count(*) FROM \"{table}\" t WHERE t::text LIKE '%CANARY%words%' OR t::text LIKE '%{TOKEN}%'"
        );
        let found: i64 = sqlx::query_scalar(&sql).fetch_one(&lab.pool).await.unwrap();
        assert_eq!(found, 0, "{table}");
    }
}

#[tokio::test]
async fn one_agent_cannot_take_every_seat() {
    let (sonde, url) = Sonde::start().await;
    let lab = Lab::new().await;
    let lab = Arc::new(with_web(&lab, &url).await);
    let (_, cookie) = lab.owner().await;
    let agent = Arc::new(lab.connect(&cookie, "Codex", "zack-cli").await);
    let mut slow = JoinSet::new();
    for _ in 0..2 {
        let (lab, agent) = (lab.clone(), agent.clone());
        slow.spawn(async move {
            let input = json!({ "url": "https://slow.test/" });
            agent
                .op(&lab, "web.read", input, "read-000000000000001")
                .await
                .is(200);
        });
    }
    while sonde.seen().len() < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let input = json!({ "query": "a" });
    agent
        .op(&lab, "web.search", input.clone(), "read-000000000000002")
        .await
        .is(429);
    sonde.go.notify_waiters();
    while let Some(done) = slow.join_next().await {
        done.unwrap();
    }
    agent
        .op(&lab, "web.search", input, "read-000000000000003")
        .await
        .is(200);
}

/// One agent at its browser, over MCP.
struct Browsing<'a> {
    lab: &'a Lab,
    agent: &'a Device,
}
impl Browsing<'_> {
    async fn act(&self, key: &str, input: Value) -> (Value, bool) {
        let call = json!({ "op": "web.browse", "input": input,
            "idempotency_key": format!("browse-000000000-{key}") });
        self.agent.tool(self.lab, "/mcp", "zack_write", call).await
    }
    async fn open(&self, key: &str, url: &str) -> Value {
        let (value, failed) = self.act(key, json!({ "act": "open", "url": url })).await;
        assert!(!failed, "{value}");
        value["data"]["session"].clone()
    }
    async fn refused(&self, key: &str, input: Value, code: &str) -> Value {
        let (value, failed) = self.act(key, input).await;
        assert!(failed && value["error"]["code"] == code, "{value}");
        value["error"].clone()
    }
}
impl Sonde {
    fn count(&self, method: &str, end: &str) -> usize {
        let seen = self.seen();
        let these = seen.iter().filter(|s| s.method == method);
        these.filter(|s| s.path.ends_with(end)).count()
    }
}

#[tokio::test]
async fn an_agent_uses_a_browser_and_its_person_sees_it() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    let _log = tracing::subscriber::set_default(subscriber);
    let (sonde, url) = Sonde::start().await;
    let lab = Lab::new().await;
    // Only where the server says that its Sonde has one.
    let without = with_web(&lab, &url).await;
    let (_, cookie) = without.owner().await;
    let agent = without.connect(&cookie, "Codex", "zack-cli").await;
    let list = agent.rpc(&without, "/mcp", "tools/list", json!({})).await;
    assert!(!list.to_string().contains("web.browse"), "{list}");
    let shop = json!({ "act": "open", "url": "https://shop.test/?q=CANARY" });
    let here = Browsing {
        lab: &without,
        agent: &agent,
    };
    let error = here.refused("0", shop.clone(), "invalid_input").await;
    assert!(error.to_string().contains("ZACK_WEB_BROWSER"), "{error}");
    assert!(sonde.seen().is_empty());

    let lab = with_a(&without, &url, true).await;
    let list = agent.rpc(&lab, "/mcp", "tools/list", json!({})).await;
    let listed: Value = serde_json::from_str(&tools_list(WebAccess::Browses)).unwrap();
    assert_eq!(list["result"], listed);
    assert_eq!(
        lab.get("/api/health", "").await.json()["meta"]["browser"],
        true
    );
    let ask = serde_json::from_value(json!({ "name": "web.browse" })).unwrap();
    let told = ops_for_agents(&ask, WebAccess::Browses)
        .unwrap()
        .to_string();
    assert!(told.contains("password") && told.len() < 2_000, "{told}");

    let here = Browsing {
        lab: &lab,
        agent: &agent,
    };
    let session = here.open("1", "https://shop.test/?q=CANARY").await;
    let seen = sonde.seen();
    assert_eq!(seen[0].path, "/api/sessions");
    assert_eq!(seen[0].token, format!("Bearer {TOKEN}"));
    assert_eq!(
        seen[0].body,
        json!({ "timeout_secs": 3600, "keep_alive": true })
    );
    assert_eq!(
        seen[1].body,
        json!({ "action": "navigate", "url": "https://shop.test/?q=CANARY", "screenshot": true })
    );
    // The same call again is the same browser.
    assert_eq!(here.open("1", "https://shop.test/?q=CANARY").await, session);
    assert_eq!(sonde.seen().len(), 2);

    let click = json!({ "act": "click", "session": session, "element": "e1" });
    let (first, _) = here.act("2", click.clone()).await;
    let text = first["data"]["text"].as_str().unwrap();
    assert!(text.starts_with(UNTRUSTED), "{text}");
    assert!(
        text.contains("+Thanks") && text.contains("(alert), now closed: one two"),
        "{text}"
    );
    // Sonde's own names would open it past Zack.
    assert!(!first.to_string().contains("sess_") && !first.to_string().contains("ws://"));
    let (again, _) = here.act("2", click.clone()).await;
    assert_eq!(again, first);
    let other = json!({ "act": "click", "session": session, "element": "e2" });
    here.refused("2", other, "idempotency_conflict").await;
    let (look, _) = here
        .act("3", json!({ "act": "look", "session": session }))
        .await;
    assert!(look["data"]["text"].as_str().unwrap().contains(PAGE));
    here.refused("2", click.clone(), "idempotency_conflict")
        .await;
    let old = json!({ "act": "click", "session": session, "element": "e9" });
    let error = here.refused("4", old, "not_found").await;
    assert!(error.to_string().contains("look"), "{error}");
    let clicks = sonde.seen();
    let clicks = clicks.iter().filter(|s| s.body["action"] == "click");
    assert_eq!(clicks.count(), 2);

    // Nobody else has it, not even another agent of the same person.
    let second = lab.connect(&cookie, "Claude", "zack-cli").await;
    let there = Browsing {
        lab: &lab,
        agent: &second,
    };
    there.refused("5", click.clone(), "not_found").await;
    let close = json!({ "act": "close", "session": session });
    there.refused("6", close, "not_found").await;
    assert_eq!(sonde.count("DELETE", ""), 0);

    // Its person sees where it is, and what it showed last.
    let page = lab.get("/agents", &cookie).await.is(200);
    check_page("agents", &page);
    assert!(page.body.contains("Browser of Codex") && page.body.contains("<small>shop.test<"));
    assert!(!page.body.contains("CANARY"));
    let picture = format!("/agents/browser/{}", session.as_str().unwrap());
    assert!(page.body.contains(&picture), "{}", page.body);
    let png = lab.get(&picture, &cookie).await.is(200);
    assert_eq!(png.headers["content-type"], "image/png");
    assert_eq!(png.headers["cache-control"], "no-store");
    assert!(png.body.contains("words of a picture"));
    let (_, email) = lab.human("noor", "admin").await;
    let colleague = lab.sign_in(&email).await;
    lab.connect(&colleague, "Hermes", "zack-cli").await;
    let theirs = lab.get("/agents", &colleague).await.is(200);
    assert!(!theirs.body.contains("shop.test"));
    lab.get(&picture, &colleague).await.is(404);
    assert_ne!(lab.get(&picture, "").await.status, StatusCode::OK);
    let stop = async |cookie: &str| {
        let csrf = lab.get("/agents", cookie).await.is(200).hidden("csrf");
        let fields = [
            ("csrf", csrf.as_str()),
            ("browser", session.as_str().unwrap()),
            ("action", "stop"),
        ];
        lab.submit("/agents", cookie, &fields).await
    };
    stop(&colleague).await;
    assert_eq!(sonde.count("DELETE", ""), 0);
    stop(&cookie).await.is(303);
    assert_eq!(sonde.count("DELETE", ""), 1);
    let error = here.refused("7", click, "not_found").await;
    assert!(error.to_string().contains("stopped it"), "{error}");
    let page = lab.get("/agents", &cookie).await.is(200);
    assert!(!page.body.contains("Browser of"));
    lab.get(&picture, &cookie).await.is(404);

    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(
        log.contains("web.browse") && log.contains("shop.test"),
        "{log}"
    );
    assert!(!log.contains("CANARY"), "{log}");
}

#[tokio::test]
async fn a_browser_stays_on_the_public_web() {
    let (sonde, url) = Sonde::start().await;
    let lab = Lab::new().await;
    let lab = with_a(&lab, &url, true).await;
    let (_, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let here = Browsing {
        lab: &lab,
        agent: &agent,
    };
    let open = |url: &str| json!({ "act": "open", "url": url });
    for (n, url) in [
        "http://10.0.0.1/",
        "http://db:5432/",
        "http://127.0.0.1/",
        "https://example.com:8443/",
        "http://169.254.169.254/latest/",
    ]
    .iter()
    .enumerate()
    {
        here.refused(&format!("a{n}"), open(url), "forbidden").await;
    }
    for (n, url) in ["file:///etc/passwd", "https://a:b@a.test/", "about:blank"]
        .iter()
        .enumerate()
    {
        here.refused(&format!("b{n}"), open(url), "invalid_input")
            .await;
    }
    assert!(sonde.seen().is_empty(), "Sonde heard of it");
    // Where a redirect leads, and where a public name does, only the browser finds out.
    here.refused("c1", open("https://leads-inside.test/"), "forbidden")
        .await;
    here.refused("c2", open("https://named-inside.test/"), "forbidden")
        .await;
    here.refused("c3", open("https://gone.test/"), "unavailable")
        .await;
    // Nobody has the session of these, so none stays.
    assert_eq!(sonde.count("DELETE", ""), 3);
    let session = here.open("d1", "https://shop.test/").await;
    let away = json!({ "act": "click", "session": session, "element": "e8" });
    let error = here.refused("d2", away, "forbidden").await;
    assert!(error.to_string().contains("closed"), "{error}");
    let look = json!({ "act": "look", "session": session });
    here.refused("d3", look, "not_found").await;
    assert_eq!(sonde.count("DELETE", ""), 4);
    // What Sonde could do beyond that has no word here.
    for (n, input) in [
        json!({ "act": "evaluate", "session": session, "text": "1" }),
        json!({ "act": "look", "session": session, "action": "upload" }),
        json!({ "act": "open", "url": "https://shop.test/", "profile_id": "mine" }),
        json!({ "act": "click", "session": session }),
    ]
    .into_iter()
    .enumerate()
    {
        here.refused(&format!("e{n}"), input, "invalid_input").await;
    }
    // It can send a form, so an agent that has to ask first has none. The next act notices.
    let session = here.open("g1", "https://shop.test/").await;
    let switch = async |commit: bool| {
        let sql = "UPDATE actors SET policy=$2 WHERE id=$1";
        let query = sqlx::query(sql).bind(agent.id("actor_id"));
        let query = query.bind(json!({ "commit": commit }));
        query.execute(&lab.pool).await.unwrap();
    };
    switch(false).await;
    let before = sonde.seen().len();
    let look = json!({ "act": "look", "session": session });
    let error = here.refused("g2", look, "forbidden").await;
    assert!(error.to_string().contains("Require my approval"), "{error}");
    here.refused("g3", open("https://shop.test/"), "forbidden")
        .await;
    assert_eq!(sonde.seen().len(), before);
    let close = json!({ "act": "close", "session": session });
    assert!(!here.act("g4", close).await.1);
    switch(true).await;
    // It is a write, so whoever may only read has none.
    sqlx::query(
        "UPDATE connections SET scopes='{read}' WHERE workspace_id=$1 AND client_id='zack-cli'",
    )
    .bind(lab.ws)
    .execute(&lab.pool)
    .await
    .unwrap();
    here.refused("f", open("https://shop.test/"), "forbidden")
        .await;
}

#[tokio::test]
async fn an_agent_has_two_browsers_and_a_stop_does_not_wait() {
    let (sonde, url) = Sonde::start().await;
    let lab = Lab::new().await;
    let lab = Arc::new(with_a(&lab, &url, true).await);
    let (_, cookie) = lab.owner().await;
    let agent = Arc::new(lab.connect(&cookie, "Codex", "zack-cli").await);
    let here = Browsing {
        lab: &lab,
        agent: &agent,
    };
    let first = here.open("1", "https://shop.test/").await;
    let slow = {
        let (lab, agent) = (lab.clone(), agent.clone());
        tokio::spawn(async move {
            let here = Browsing {
                lab: &lab,
                agent: &agent,
            };
            let input = json!({ "act": "open", "url": "https://slow.test/" });
            here.act("2", input).await
        })
    };
    while sonde.count("POST", "/act") < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let third = json!({ "act": "open", "url": "https://shop.test/" });
    let error = here.refused("3", third.clone(), "rate_limited").await;
    assert!(
        error.to_string().contains(first.as_str().unwrap()),
        "{error}"
    );
    // Its person sees the one that still loads, and stops it.
    let page = lab.get("/agents", &cookie).await.is(200);
    assert!(page.body.contains("No picture yet"), "{}", page.body);
    let row = page.body.split("<li>").find(|r| r.contains("slow.test"));
    let id = row.unwrap().split("name=\"browser\" value=\"").nth(1);
    let id = id.unwrap().split('"').next().unwrap();
    let csrf = page.hidden("csrf");
    let fields = [("csrf", &*csrf), ("browser", id), ("action", "stop")];
    lab.submit("/agents", &cookie, &fields).await.is(303);
    let (value, failed) = slow.await.unwrap();
    assert!(failed && value["error"]["code"] == "not_found", "{value}");
    assert_eq!(sonde.count("DELETE", ""), 1);
    here.open("4", "https://shop.test/").await;
    here.refused("5", third.clone(), "rate_limited").await;
    let close = json!({ "act": "close", "session": first });
    assert!(!here.act("6", close).await.1);
    here.open("7", "https://shop.test/").await;
    // Four of a workspace, whoever has them.
    let second = lab.connect(&cookie, "Claude", "zack-cli").await;
    let there = Browsing {
        lab: &lab,
        agent: &second,
    };
    there.open("8", "https://shop.test/").await;
    there.open("9", "https://shop.test/").await;
    let last = lab.connect(&cookie, "Hermes", "zack-cli").await;
    let there = Browsing {
        lab: &lab,
        agent: &last,
    };
    there.refused("10", third, "rate_limited").await;
}
