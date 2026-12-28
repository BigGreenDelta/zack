//! `web.search` and `web.read` through the real router and Postgres, against a stand-in for
//! Sonde that writes down what it gets.
use super::*;
use std::{io::Write, sync::Mutex};
use tokio::{net::TcpListener, sync::Notify};
use zack_proto::{UNTRUSTED, ops_for_agents, tools_list, web_operation};

const TOKEN: &str = "CANARY-sonde-token-81";
const WORDS: &str = "CANARY words of a search 4471";
const PAGE: &str = "CANARY words of a page 9035";

#[derive(Clone, Debug)]
struct Seen {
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
        let body: Value = serde_json::from_slice(&body).unwrap();
        self.seen.lock().unwrap().push(Seen {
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
        let url = body["url"].as_str().unwrap();
        let text = match url {
            "http://db:5432/" => return fail(403, "egress_blocked", "db is 172.18.0.2"),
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
    let mut core = Core::new(lab.core.pool.clone(), Some(root()));
    core.public_origin = ORIGIN.into();
    core.dev_mode = true;
    let config = ServerConfig {
        web_url: Some(url.into()),
        web_token: Some(TOKEN.into()),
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
    assert!(list.contains(&*tools_list(true)), "{list}");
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
        let told = ops_for_agents(&ask, true).unwrap().to_string();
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
            json!({ "url": "http://db:5432" }),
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
            "yahoo: timeout",
        ),
    ] {
        let (value, failed) = agent.tool(&lab, "/mcp", "zack_read", read(op, input)).await;
        let said = value.to_string();
        assert!(
            failed && value["error"]["code"] == code && said.contains(words),
            "{said}"
        );
        assert!(
            !said.contains("172.18") && !said.contains("CANARY"),
            "{said}"
        );
    }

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
    for _ in 0..4 {
        let (lab, agent) = (lab.clone(), agent.clone());
        slow.spawn(async move {
            let input = json!({ "url": "https://slow.test/" });
            agent
                .op(&lab, "web.read", input, "read-000000000000001")
                .await
                .is(200);
        });
    }
    while sonde.seen().len() < 4 {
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
