//! What a computer does when the account of its agent or the service behind it stops the work. The
//! lines are the ones that Claude Code writes, see `src/ending.rs`.
use super::*;

const CARD: &str = "Go on at 14:20 UTC";

/// How the turn of a client ends: with this line in its record. `%t` is when it wrote that.
fn ends(kind: &str, until: chrono::DateTime<chrono::Utc>) -> String {
    let more = match kind {
        "limit" => {
            json!({"error":"rate_limit","quotaLimits":{"status":"rejected","resetsAt":until.timestamp()}})
        }
        "signed out" => json!({"error":"authentication_failed"}),
        "refused" => json!({"error":"billing_error"}),
        _ => json!({"error":"server_error"}),
    };
    let mut line = json!({"type":"assistant","timestamp":"%t","isApiErrorMessage":true,
        "message":{"role":"assistant","content":[{"type":"text","text":"It stopped"}]}});
    for (name, value) in more.as_object().unwrap() {
        line[name] = value.clone();
    }
    line.to_string()
}
/// The same, written just now.
fn ended(kind: &str, until: chrono::DateTime<chrono::Utc>) -> String {
    ends(kind, until).replace("%t", &now().to_rfc3339())
}
fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now()
}
fn soon(seconds: i64) -> chrono::DateTime<chrono::Utc> {
    now() + chrono::Duration::seconds(seconds)
}
impl Shop {
    fn home(&self) -> &Path {
        &self.desk.bench.home.0
    }
    /// From now on every turn of the client ends like this, or in peace.
    fn client(&self, end: Option<&str>) {
        let record = match end {
            Some(end) => format!("{CLAUDE_LINE}\\n{end}"),
            None => CLAUDE_LINE.into(),
        };
        system::claude(self.home(), &record);
    }
    fn file(&self) -> PathBuf {
        self.profile().join("rests.json")
    }
    fn rests(&self) -> Option<Value> {
        serde_json::from_slice(&fs::read(self.file()).ok()?).ok()
    }
    /// A run that rests, as an earlier listener left it.
    fn rested(&self, change: impl FnOnce(&mut Value)) {
        let mut run = self.rests().unwrap();
        change(&mut run);
        fs::write(self.file(), run.to_string()).unwrap();
    }
    fn accounts(&self) -> Vec<Value> {
        let all = self.desk.mock.to("/api/v1/runner/account");
        all.iter().map(Call::json).collect()
    }
    fn paused(&self, paused: Value) {
        self.desk.known.lock().unwrap()["paused"] = paused;
    }
    fn answers(&self, id: &Value, text: &str) {
        let id = id.as_str().unwrap().to_owned();
        let said = ("answered".into(), text.into());
        self.desk.states.lock().unwrap().insert(id, said);
        self.desk.news.notify_one();
    }
    /// An issue came, its client began and stopped like this, and it rests.
    async fn stops(&self, kind: &str, seconds: i64) -> tokio::process::Child {
        self.client(Some(&ends(kind, soon(seconds))));
        self.says(json!({"paused":{}}));
        let (child, _) = listener(&self.desk.bench).await;
        let all = json!({"issues":[self.task(Value::Null)],"then":self.known(""),"paused":{}});
        self.says(all);
        self.desk.news.notify_one();
        until("the rest", || {
            self.rests().is_some_and(|run| run["rest"]["told"] == true)
        })
        .await;
        child
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_limit_the_same_session_goes_on_by_itself() {
    let shop = Shop::new().await;
    let mut child = shop.stops("limit", 9).await;
    let run = shop.rests().unwrap();
    // The place is free for the other profiles of this computer.
    assert!(!shop.place().join("run.json").exists());
    assert_eq!(shop.accounts().len(), 1);
    let said = &shop.accounts()[0];
    assert!(said["halted"]["limited_until"].is_string() && said["ask"].is_null());
    assert_eq!(said["issue"], json!(ISSUE));
    let status = out(&shop.desk.bench.zack(&["runner", "status"], "").await);
    assert!(status.contains("Z-5 goes on at "), "{status}");
    shop.client(None);
    assert_eq!(shop.desk.starts().len(), 1, "not before the time");
    until("the next turn", || shop.desk.starts().len() == 2).await;
    let session = run["seat"]["session"].as_str().unwrap();
    let start = &shop.desk.starts()[1];
    assert!(start.contains(&format!("--resume {session} ")), "{start}");
    assert!(start.contains("Go on with issue Z-5"), "{start}");
    // The limit of the turn before is over. This one ended without a result.
    until("the card", || !shop.cards().is_empty()).await;
    assert!(shop.cards()[0].contains("It ended without handing in"));
    child.kill().await.unwrap();
    assert!(shop.rests().is_none());
    let comments = shop.comments();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(comments[0].contains("Its account is at its limit until "));
    assert_eq!(shop.accounts().len(), 1);
    assert_eq!(shop.desk.mock.op("issue.transition").len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_the_second_time_a_person_decides() {
    for (answer, goes) in [(CARD, true), ("Leave it", false), ("Give it to Ben", false)] {
        let shop = Shop::new().await;
        let mut child = shop.stops("limit", 3600).await;
        child.kill().await.unwrap();
        // It went on twice already, and now it stops for the third time.
        shop.rested(|run| {
            (run["again"], run["rest"]["until"]) = (json!(2), json!(now()));
        });
        shop.client(Some(&ends("limit", soon(12))));
        shop.paused(json!({"go":CARD}));
        let (mut child, _) = listener(&shop.desk.bench).await;
        until("the question", || shop.accounts().len() == 2).await;
        let ask = shop.accounts()[1]["ask"].clone();
        assert!(ask.is_string());
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(shop.desk.starts().len(), 2, "nobody said yes");
        shop.client(None);
        shop.answers(&ask, answer);
        until("the end of the rest", || shop.rests().is_none()).await;
        if goes {
            until("the next turn", || shop.desk.starts().len() == 3).await;
        } else {
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert_eq!(shop.desk.starts().len(), 2);
            // Its folder still goes along if somebody else gets the issue.
            assert!(shop.desk.asks().get(ISSUE).unwrap().unwrap().known);
            assert!(shop.cards().is_empty(), "no second card");
        }
        child.kill().await.unwrap();
        assert_eq!(shop.accounts().len(), 2);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_that_failed_is_tried_again_and_a_sign_in_needs_a_person() {
    let shop = Shop::new().await;
    let mut child = shop.stops("service", 0).await;
    child.kill().await.unwrap();
    let run = shop.rests().unwrap();
    let until_then: chrono::DateTime<chrono::Utc> =
        run["rest"]["until"].as_str().unwrap().parse().unwrap();
    assert!(until_then > soon(90) && until_then < soon(130));
    // Nobody has to know that, and the account is as it was.
    assert!(shop.comments().is_empty() && shop.cards().is_empty());
    assert_eq!(shop.accounts()[0]["halted"], Value::Null);
    shop.rested(|run| run["rest"]["until"] = json!(now()));
    shop.client(Some(&ends("signed out", now())));
    shop.paused(json!({"go":"Go on"}));
    let (mut child, _) = listener(&shop.desk.bench).await;
    until("the question", || shop.accounts().len() == 2).await;
    let said = shop.accounts()[1].clone();
    assert_eq!(said["halted"], "signed_out");
    shop.client(Some(&ends("refused", now())));
    shop.answers(&said["ask"], "Go on");
    until("the word that it is free", || shop.accounts().len() == 3).await;
    assert_eq!(shop.accounts()[2]["halted"], Value::Null);
    // What the service will refuse again is told in its own words.
    until("the card", || !shop.cards().is_empty()).await;
    child.kill().await.unwrap();
    assert!(shop.cards()[0].contains("It ended: It stopped"));
    assert_eq!(shop.desk.starts().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_goes_to_another_agent_leaves_without_last_words() {
    let shop = Shop::new().await;
    fs::write(shop.repo.join("file"), "main").unwrap();
    let mut child = shop.stops("limit", 3600).await;
    let folder = shop.repo.with_file_name("till.zack").join("z-5");
    fs::write(folder.join("file"), "half").unwrap();
    shop.says(json!({"leaving":shop.leaving(),"paused":{}}));
    shop.desk.news.notify_one();
    until("the departure", || !shop.left().is_empty()).await;
    child.kill().await.unwrap();
    let left = shop.left();
    let commit = left[0]["commit"].as_str().unwrap();
    assert_eq!(git(&shop.repo, &format!("show {commit}:file")), "half");
    assert_eq!(left[0]["noted"], false);
    assert_eq!((shop.asked(), shop.desk.starts().len()), (0, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whoever_stops_the_computer_stops_what_rests() {
    let shop = Shop::new().await;
    let mut child = shop.stops("limit", 4).await;
    // What the server says once it knows.
    let mut known = shop.known(&shop.claim().unwrap());
    known["folder"] = Value::Null;
    shop.says(json!({"on":false,"known":known,"paused":{}}));
    let said = shop.desk.bench.zack(&["runner", "stop"], "").await;
    assert!(said.status.success(), "{}", err(&said));
    assert!(shop.rests().is_none());
    assert!(shop.cards()[0].contains("It was stopped."));
    shop.client(None);
    tokio::time::sleep(Duration::from_secs(6)).await;
    child.kill().await.unwrap();
    assert_eq!(shop.desk.starts().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_at_its_limit_starts_nothing_new() {
    let shop = Shop::new().await;
    let seat = shop.desk.seat(1);
    let account = format!("claude {}", seat.config.unwrap().display());
    shop.write("limits.json", &json!({account:soon(6)}), &shop.place());
    let (mut child, _) = listener(&shop.desk.bench).await;
    shop.says(json!({"issues":[shop.task(Value::Null)],"then":shop.known("")}));
    shop.desk.news.notify_one();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(shop.claim().is_none());
    tokio::time::sleep(Duration::from_secs(4)).await;
    shop.desk.news.notify_one();
    until("the claim", || shop.claim().is_some()).await;
    child.kill().await.unwrap();
}

/// A session that a person opened themselves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_of_a_person_is_one_card() {
    for goes in [true, false] {
        let shop = Shop::new().await;
        shop.says(json!({"paused":{"go":CARD}}));
        let seat = shop.desk.seat(1);
        let record = shop
            .home()
            .join(format!("claude/projects/p/{}.jsonl", seat.session));
        let write = |line: &str| {
            let mut file = fs::OpenOptions::new().append(true).open(&record).unwrap();
            std::io::Write::write_all(&mut file, format!("{line}\n").as_bytes()).unwrap();
        };
        write(&ended("limit", soon(8)));
        let (mut child, socket) = listener(&shop.desk.bench).await;
        let mut window = Window::open(&shop.desk, &socket, 1).await;
        until("the question", || !shop.accounts().is_empty()).await;
        let said = shop.accounts()[0].clone();
        assert!(said["halted"]["limited_until"].is_string() && said["issue"].is_null());
        assert_eq!(said["client"], "Claude Code");
        if goes {
            // The window is closed by then, and the answer waits for the time.
            window.close();
            shop.client(None);
            shop.answers(&said["ask"], CARD);
            shop.desk.signal(said["ask"].as_str().unwrap());
            until("the next turn", || !shop.desk.starts().is_empty()).await;
            assert!(now().timestamp() >= time(&said).timestamp());
            assert!(shop.desk.starts()[0].contains(&format!("--resume {}", seat.session)));
        } else {
            // They went on in the window themselves, so nobody has to decide it any more.
            write(HELLO);
            for state in ["working", "idle"] {
                let open = json!({"seat":seat,"state":state,"new":false});
                window.say(&json!({"type":"attach","open":[open]})).await;
            }
            until("the end of the card", || {
                !shop.desk.mock.op("request.stop").is_empty()
            })
            .await;
            drop(window);
        }
        // Whoever did a turn shows that the account works.
        until("the word that it is free", || {
            shop.accounts().last().unwrap()["halted"].is_null()
        })
        .await;
        child.kill().await.unwrap();
        let mut asked = shop.accounts();
        asked.retain(|account| account["ask"].is_string());
        assert_eq!(asked.len(), 1);
    }
}
/// Zack in the window says how that was started, because the window can be closed by the time that
/// the session goes on. How the listener was started says nothing about it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_says_how_it_was_started() {
    let shop = Shop::new().await;
    shop.says(json!({"paused":{"go":CARD}}));
    let seat = shop.desk.seat(1);
    let record = format!("claude/projects/p/{}.jsonl", seat.session);
    let limit = ended("limit", soon(60));
    shop.desk.bench.home.write(&record, &format!("{limit}\n"));
    let (mut child, _) = listener(&shop.desk.bench).await;
    let (mut window, input, entry) = client(&shop.desk).await;
    let busy = fs::read_to_string(&entry).unwrap();
    fs::write(&entry, busy.replace("busy", "idle")).unwrap();
    until("the question", || !shop.accounts().is_empty()).await;
    let id = shop.accounts()[0]["ask"].as_str().unwrap().parse().unwrap();
    let asked = shop.desk.asks().get(id).unwrap().unwrap().seat;
    assert!(asked.path.is_some());
    let trouble = asked.terms.unwrap().trouble().unwrap_or_default();
    assert!(!trouble.contains("how it was started"), "{trouble}");
    drop(input);
    window.kill().await.unwrap();
    child.kill().await.unwrap();
}
/// It goes on after the answer, and stops again before it read anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_that_stops_again_is_not_forgotten() {
    for kind in ["limit", "service"] {
        let shop = Shop::new().await;
        shop.says(json!({"paused":{"go":CARD}}));
        let seat = shop.desk.seat(1);
        let record = format!("claude/projects/p/{}.jsonl", seat.session);
        let limit = ended("limit", soon(8));
        shop.desk
            .bench
            .home
            .write(&record, &format!("{HELLO}\n{limit}\n"));
        let (mut child, socket) = listener(&shop.desk.bench).await;
        let window = Window::open(&shop.desk, &socket, 1).await;
        until("the question", || !shop.accounts().is_empty()).await;
        let first = shop.accounts()[0]["ask"].clone();
        window.close();
        shop.client(Some(&ends(kind, soon(3600))));
        shop.answers(&first, CARD);
        shop.desk.signal(first.as_str().unwrap());
        until("the next turn", || !shop.desk.starts().is_empty()).await;
        let card = first.as_str().unwrap().parse().unwrap();
        if kind == "limit" {
            until("the next card", || {
                let mut all = shop.accounts();
                all.retain(|said| said["ask"].is_string() && said["ask"] != first);
                !all.is_empty()
            })
            .await;
        } else {
            until("the next try", || {
                let ask = shop.desk.asks().get(card).unwrap().unwrap();
                ask.rested == 1 && ask.answered.is_some_and(|a| a.at > now())
            })
            .await;
            // A look at the record does not take it away.
            tokio::time::sleep(Duration::from_secs(6)).await;
            assert!(shop.desk.asks().get(card).unwrap().is_some());
        }
        child.kill().await.unwrap();
    }
}
/// OpenCode has no record that shows whether it changed.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_in_opencode_gets_its_card_too() {
    let shop = Shop::new().await;
    shop.says(json!({"paused":{"go":CARD}}));
    let line = json!({"type":"idle","time":{"created":now().timestamp_millis()},
        "error":{"type":"provider.rate-limit","message":"Later","retryAfterMs":7_200_000}});
    let said = json!({"data":[line]}).to_string();
    let said = shop.desk.bench.home.write("said.json", &said);
    let script = format!("#!/bin/sh\ncat '{}'\n", said.display());
    script::program(&shop.home().join("bin/opencode"), &script);
    let mut seat = json!(shop.desk.seat(1));
    seat["host"] = json!("opencode");
    seat["session"] = json!("ses_1");
    let (mut child, socket) = listener(&shop.desk.bench).await;
    let mut line = os::connect(&socket).await.unwrap();
    for state in ["working", "idle"] {
        let news = json!({"type":"attach","open":[{"seat":seat,"state":state,"new":false}]});
        let sent = line.write_all(format!("{news}\n").as_bytes()).await;
        sent.unwrap();
        tokio::time::sleep(Duration::from_secs(6)).await;
    }
    until("the question", || !shop.accounts().is_empty()).await;
    let said = shop.accounts()[0].clone();
    assert!(said["halted"]["limited_until"].is_string() && said["ask"].is_string());
    assert_eq!(said["client"], "OpenCode");
    child.kill().await.unwrap();
}
fn time(account: &Value) -> chrono::DateTime<chrono::Utc> {
    let at = &account["halted"]["limited_until"];
    at.as_str().unwrap().parse().unwrap()
}
