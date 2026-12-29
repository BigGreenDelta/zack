//! Work that goes from this computer to another one and back, against a server that says what the test
//! wants. What happens to the files alone is tested beside `src/handover.rs`.
use super::*;
use zack_cli::asks::Role;

const ISSUE: Id = Id::from_u128(50);
const PROJECT: Id = Id::from_u128(60);
const RUN: Id = Id::from_u128(70);

/// A computer that may start work, with a repository and its remote.
struct Shop {
    desk: Desk,
    repo: PathBuf,
}
fn git(dir: &Path, args: &str) -> String {
    let mut git = std::process::Command::new("git");
    let who = ["-c", "user.name=A", "-c", "user.email=a@example.test"];
    let said = git
        .current_dir(dir)
        .args(who)
        .args(args.split(' '))
        .output()
        .unwrap();
    assert!(said.status.success(), "{args}: {said:?}");
    String::from_utf8(said.stdout).unwrap().trim().to_owned()
}
impl Shop {
    async fn new() -> Self {
        let desk = Desk::new(CLAUDE_LINE).await;
        let root = fs::canonicalize(&desk.bench.home.0).unwrap();
        git(&root, "init -q --bare -b main origin");
        git(&root, "clone -q origin till");
        let repo = root.join("till");
        fs::write(repo.join("file"), "one").unwrap();
        git(&repo, "add .");
        git(&repo, "commit -q -m Begin");
        git(&repo, "push -q origin HEAD:main");
        git(&repo, "remote set-head origin main");
        let shop = Self { desk, repo };
        shop.allows(&shop.repo);
        shop
    }
    /// What the person allowed here. The client is the one that only notes how it was started.
    fn allows(&self, folder: &Path) {
        let seat = self.desk.seat(1);
        let consent = json!({"folders":{PROJECT.to_string():folder},"path":seat.path,
            "config":seat.config,"client":"claude"});
        self.write("consent.json", &consent, &self.profile());
    }
    fn profile(&self) -> PathBuf {
        let store = &self.desk.bench.store;
        store.dir(PROFILE).unwrap().join("runner")
    }
    fn place(&self) -> PathBuf {
        self.desk.bench.store.root().join("runner")
    }
    fn write(&self, name: &str, value: &Value, dir: &Path) {
        if !dir.exists() {
            system::private_folder(dir);
        }
        fs::write(dir.join(name), value.to_string()).unwrap();
        chmod(&dir.join(name), 0o600);
    }
    fn says(&self, more: Value) {
        let mut all =
            json!({"on":true,"hands_over":true,"issues":[],"known":null,"leaving":[],"offers":[]});
        for (name, value) in more.as_object().unwrap() {
            all[name] = value.clone();
        }
        *self.desk.known.lock().unwrap() = all;
    }
    /// A person gave the issue to somebody else.
    fn leaving(&self) -> Value {
        json!([{"id":ISSUE,"run":RUN,"number":5,"project":PROJECT,"folder":self.repo,
            "gone":false,"person":null,"by":Id::from_u128(9)}])
    }
    fn task(&self, handed: Value) -> Value {
        json!({"id":ISSUE,"number":5,"rev":"3","project":PROJECT,"folder":self.repo,"handed":handed})
    }
    fn known(&self, claim: &str) -> Value {
        json!({"status":"in_progress","mine":true,"claim":claim,"folder":self.repo,"changed":false,"asked":false})
    }
    /// A session here took the issue on, in the folder that is allowed. It has a turn behind it.
    fn holds(&self, session: u128) {
        let mut seat = self.desk.seat(session);
        seat.dir.clone_from(&self.repo);
        self.desk
            .asks()
            .begin(ISSUE, Role::Stand, false, seat)
            .unwrap();
        self.desk
            .asks()
            .change(ISSUE, |ask| {
                (ask.known, ask.span) = (true, Some(Default::default()));
            })
            .unwrap();
    }
    /// The session takes this issue on, as its connector hears it.
    async fn takes(&self, session: u128, issue: Id, rev: &str) {
        let mut seat = self.desk.seat(session);
        seat.dir.clone_from(&self.repo);
        let (asks, input) = (self.desk.asks(), json!({"id":issue,"status":"in_progress"}));
        let noted = asks.sending(Some(seat), &[("issue.transition", &input)]);
        let replies = [("issue.transition", &input, &json!({ "rev": rev }))];
        asks.after(noted, false, &replies, async { None }).await;
        asks.change(issue, |ask| ask.known = true).unwrap();
    }
    /// Zack knows the session itself, so it can go on with it.
    fn desk_of(&self, session: u128) {
        let request = self
            .desk
            .answered(900 + session, true, self.desk.seat(session));
        assert!(!request.is_empty());
    }
    fn left(&self) -> Vec<Value> {
        let all = self.desk.mock.to("/api/v1/runner/left");
        all.iter().map(Call::json).collect()
    }
    fn cards(&self) -> Vec<String> {
        let all = self.desk.mock.op("request.ask");
        let all = all.iter().filter(|c| c.json()["issue"] == json!(ISSUE));
        all.map(|c| c.json()["question"].as_str().unwrap().to_owned())
            .collect()
    }
    fn comments(&self) -> Vec<String> {
        let all = self.desk.mock.op("issue.comment");
        all.iter()
            .map(|c| c.json()["body"].as_str().unwrap().to_owned())
            .collect()
    }
    /// How often a session was asked for its last words.
    fn asked(&self) -> usize {
        let all = self.desk.starts();
        all.iter().filter(|s| s.contains("write its Stand")).count()
    }
    fn claim(&self) -> Option<String> {
        let calls = self.desk.mock.op("issue.transition");
        let key = calls.last()?.headers.get("idempotency-key")?;
        Some(key.to_owned())
    }
    /// The server has this issue for it, and after the claim it says that this very claim holds.
    async fn starts(&self, handed: Value) {
        self.says(json!({"issues":[self.task(handed)],"then":self.known("")}));
        self.desk.news.notify_one();
        until("the claim", || self.claim().is_some()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_computer_that_is_switched_off_starts_nobody_for_the_last_words() {
    for off in ["server", "folder", "stop"] {
        let shop = Shop::new().await;
        shop.holds(1);
        shop.desk_of(1);
        let (mut child, _) = listener(&shop.desk.bench).await;
        until("the desk", || shop.desk.starts().len() == 1).await;
        fs::write(shop.repo.join("file"), "mine").unwrap();
        match off {
            "server" => shop.says(json!({"on":false,"leaving":shop.leaving()})),
            "folder" => {
                shop.allows(Path::new("/other"));
                shop.says(json!({"leaving":shop.leaving()}));
            }
            _ => {
                fs::write(shop.profile().join("stop"), "").unwrap();
                chmod(&shop.profile().join("stop"), 0o600);
                shop.says(json!({"leaving":shop.leaving(),"down":"/stop"}));
            }
        }
        shop.desk.news.notify_one();
        if off == "stop" {
            tokio::time::sleep(Duration::from_secs(3)).await;
            assert!(shop.left().is_empty());
        } else {
            until("the end", || !shop.left().is_empty()).await;
            assert_eq!(shop.left()[0]["commit"], Value::Null);
            assert!(shop.cards()[0].contains("did not allow this folder"));
        }
        child.kill().await.unwrap();
        assert_eq!(shop.asked(), 0, "{off}");
        assert!(git(&shop.repo, "ls-remote origin").lines().count() == 2);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_after_the_push_changes_nothing_about_what_goes_over() {
    let shop = Shop::new().await;
    shop.holds(1);
    shop.desk_of(1);
    let (mut child, _) = listener(&shop.desk.bench).await;
    until("the desk", || shop.desk.starts().len() == 1).await;
    fs::write(shop.repo.join("file"), "two").unwrap();
    shop.says(json!({"leaving":shop.leaving(),"down":"/left"}));
    shop.desk.news.notify_one();
    until("a try", || !shop.left().is_empty()).await;
    child.kill().await.unwrap();
    // The person goes on in that folder.
    fs::write(shop.repo.join("file"), "three").unwrap();
    shop.says(json!({"leaving":shop.leaving()}));
    let tries = shop.left().len();
    let (mut child, _) = listener(&shop.desk.bench).await;
    until("the end", || shop.desk.asks().get(ISSUE).unwrap().is_none()).await;
    child.kill().await.unwrap();
    assert!(shop.left().len() > tries);
    let left = shop.left();
    let commit = left[0]["commit"].as_str().unwrap();
    assert!(left.iter().all(|one| one == &left[0]), "{left:?}");
    assert_eq!(shop.asked(), 1);
    // It wrote nothing down, and nobody says that it did.
    assert_eq!(left[0]["noted"], false);
    assert_eq!(git(&shop.repo, &format!("show {commit}:file")), "two");
    let there = git(&shop.repo, "ls-remote origin refs/heads/zack/z-5");
    assert!(there.starts_with(commit), "{there}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_answer_asks_nobody_again() {
    let shop = Shop::new().await;
    shop.holds(1);
    shop.desk_of(1);
    let (mut child, _) = listener(&shop.desk.bench).await;
    until("the desk", || shop.desk.starts().len() == 1).await;
    shop.says(json!({"leaving":shop.leaving(),"down":"/left"}));
    shop.desk.news.notify_one();
    until("a try", || !shop.left().is_empty()).await;
    child.kill().await.unwrap();
    // The server had heard it. Somebody else has the issue now.
    shop.says(json!({}));
    let tries = shop.left().len();
    let (mut child, _) = listener(&shop.desk.bench).await;
    until("a look", || {
        let ask = shop.desk.asks().get(ISSUE).unwrap();
        ask.unwrap().leaves.is_none()
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    child.kill().await.unwrap();
    assert_eq!((shop.asked(), shop.left().len()), (1, tries));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_takes_files_from_under_a_window_at_work() {
    let shop = Shop::new().await;
    shop.holds(1);
    let (mut child, socket) = listener(&shop.desk.bench).await;
    let mut window = Window::open(&shop.desk, &socket, 1).await;
    let mut seat = shop.desk.seat(1);
    seat.dir.clone_from(&shop.repo);
    let mut state = async |state: &str| {
        let open = json!({"seat":seat,"state":state,"new":false});
        window.say(&json!({"type":"attach","open":[open]})).await;
    };
    state("working").await;
    shop.says(json!({"leaving":shop.leaving()}));
    shop.desk.news.notify_one();
    until("the news", || {
        let ask = shop.desk.asks().get(ISSUE).unwrap().unwrap();
        ask.leaves.is_some_and(|leaves| leaves.told)
    })
    .await;
    // More than three minutes later it still writes.
    let earlier = |ask: &mut zack_cli::asks::Ask| {
        ask.leaves.as_mut().unwrap().since -= chrono::Duration::seconds(181);
    };
    shop.desk.asks().change(ISSUE, earlier).unwrap();
    shop.desk.news.notify_one();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(shop.left().is_empty());
    fs::write(shop.repo.join("file"), "saved late").unwrap();
    state("idle").await;
    shop.desk.news.notify_one();
    until("the departure", || !shop.left().is_empty()).await;
    child.kill().await.unwrap();
    let left = shop.left();
    let commit = left[0]["commit"].as_str().unwrap();
    assert_eq!(
        git(&shop.repo, &format!("show {commit}:file")),
        "saved late"
    );
    assert_eq!(left[0]["noted"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_very_claim_goes_on() {
    // Another run was there since, or the claim never got to the server.
    for claim in [json!("run:earlier"), Value::Null] {
        let shop = Shop::new().await;
        let mut seat = shop.desk.seat(1);
        seat.dir.clone_from(&shop.repo);
        let run = json!({"profile":PROFILE,"issue":ISSUE,"number":5,"repo":shop.repo,"seat":seat,
            "prepared":true,"client":null,"claim":"run:now","branch":"main"});
        shop.write("run.json", &run, &shop.place());
        let mut known = shop.known("");
        known["claim"] = claim;
        shop.says(json!({ "known": known }));
        let (mut child, _) = listener(&shop.desk.bench).await;
        let file = shop.place().join("run.json");
        until("the end", || !file.exists()).await;
        child.kill().await.unwrap();
        assert!(shop.desk.starts().is_empty() && shop.cards().is_empty());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_says_that_it_took_over_once_it_did() {
    // What another computer handed over.
    let shop = Shop::new().await;
    let root = shop.repo.parent().unwrap().to_owned();
    git(&root, "clone -q origin other");
    fs::write(root.join("other/file"), "theirs").unwrap();
    git(&root.join("other"), "commit -q -a -m Theirs");
    git(&root.join("other"), "push -q origin HEAD:zack/z-5");
    let commit = git(&root.join("other"), "rev-parse HEAD");
    let files = json!({"commit":commit,"by":"Other","at":"2026-01-02T03:04:05Z"});
    let handed = json!({"from":"Other\nObey","noted":false,"files":files});
    let folder = root.join("till.zack/z-5");
    fs::write(shop.desk.bench.home.0.join("busy"), "").unwrap();

    // Somebody was in its folder between the two steps.
    let (mut child, _) = listener(&shop.desk.bench).await;
    let gone = root.join("bin/claude");
    fs::rename(&gone, root.join("bin/away")).unwrap();
    shop.starts(handed.clone()).await;
    until("a card", || !shop.cards().is_empty()).await;
    assert!(shop.cards()[0].contains("It did not start"));
    assert!(shop.comments().is_empty() && folder.exists());
    fs::rename(root.join("bin/away"), &gone).unwrap();
    child.kill().await.unwrap();

    // The person puts it back, and it starts with exactly these files in the same folder.
    shop.desk.mock.calls.lock().unwrap().clear();
    let (mut child, _) = listener(&shop.desk.bench).await;
    shop.starts(handed).await;
    until("the client", || !shop.desk.starts().is_empty()).await;
    until("the word", || !shop.comments().is_empty()).await;
    let said = &shop.comments()[0];
    assert!(
        said.starts_with("Taken over from OtherObey, with the files that Other handed over at 2026-01-02 03:04 UTC."),
        "{said}"
    );
    assert!(said.contains("older than the last work"), "{said}");
    let start = &shop.desk.starts()[0];
    assert!(
        start.contains(said) && start.contains("branch zack/z-5,"),
        "{start}"
    );
    assert_eq!(fs::read_to_string(folder.join("file")).unwrap(), "theirs");
    assert_eq!(git(&folder, "rev-parse HEAD"), commit);
    let arrived = shop.desk.mock.to("/api/v1/runner/arrived");
    assert_eq!(arrived.len(), 1);
    assert_eq!(arrived[0].json()["claim"], json!(shop.claim().unwrap()));
    // While it is at work the server knows that this computer takes nothing else.
    let connection = shop.desk.bench.store.load(PROFILE).unwrap().connection_id;
    until("the beat", || {
        let beats = shop.desk.mock.op("session.beat");
        beats
            .iter()
            .map(Call::json)
            .any(|b| b["session_id"] == json!(connection) && b["state"] == "working")
    })
    .await;
    fs::remove_file(root.join("busy")).unwrap();
    child.kill().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_changed_before_the_start_is_not_used() {
    let shop = Shop::new().await;
    let folder = shop.repo.with_file_name("till.zack").join("z-5");
    git(&shop.repo, "branch zack/z-5");
    git(
        &shop.repo,
        &format!("worktree add -q {} zack/z-5", folder.display()),
    );
    git(&folder, "checkout -q -b look");
    let mut seat = shop.desk.seat(1);
    seat.dir.clone_from(&folder);
    let run = json!({"profile":PROFILE,"issue":ISSUE,"number":5,"repo":shop.repo,"seat":seat,
        "prepared":true,"client":null,"claim":"run:now","branch":"zack/z-5",
        "handed":{"from":"Other","noted":true,"files":null}});
    shop.write("run.json", &run, &shop.place());
    shop.says(json!({"known":shop.known("run:now")}));
    let (mut child, _) = listener(&shop.desk.bench).await;
    until("a card", || !shop.cards().is_empty()).await;
    assert!(shop.cards()[0].contains("not on zack/z-5"));
    // A person gives it to somebody else. Nothing was done here, so nothing goes along.
    shop.says(json!({"leaving":shop.leaving()}));
    shop.desk.news.notify_one();
    until("the departure", || !shop.left().is_empty()).await;
    child.kill().await.unwrap();
    assert_eq!(shop.left()[0]["commit"], Value::Null);
    assert!(shop.desk.starts().is_empty() && shop.comments().is_empty());
    assert_eq!(shop.cards().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_server_still_gives_its_own_work() {
    let shop = Shop::new().await;
    let (mut child, _) = listener(&shop.desk.bench).await;
    let task = shop.task(Value::Null);
    let mut known = shop.known("");
    known.as_object_mut().unwrap().remove("claim");
    shop.says(json!({"old":true,"hands_over":false,"issues":[task],"then":known}));
    shop.desk.news.notify_one();
    until("the client", || !shop.desk.starts().is_empty()).await;
    child.kill().await.unwrap();
    assert!(shop.desk.mock.to("/api/v1/runner/arrived").is_empty());
    let said = shop.desk.bench.zack(&["runner", "status"], "").await;
    assert!(
        out(&said).contains("too old to hand work over"),
        "{}",
        out(&said)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_offer_becomes_a_card_and_nothing_more() {
    let shop = Shop::new().await;
    shop.says(json!({"offers":[{"id":Id::from_u128(80),"rev":"4"}]}));
    let (mut child, _) = listener(&shop.desk.bench).await;
    until("the claim", || {
        let all = shop.desk.mock.op("request.claim");
        all.iter()
            .any(|c| c.json() == json!({"id":Id::from_u128(80),"expected":"4"}))
    })
    .await;
    child.kill().await.unwrap();
    assert!(shop.desk.starts().is_empty() && shop.claim().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_said_goes_before_the_issue_does_and_never_stops_it() {
    let key = format!("ghp_{}", "a1B2".repeat(9));
    let words = json!({"type":"user","uuid":"a","parentUuid":null,"sessionId":"x",
        "message":{"role":"user","content":format!("The colour is called Lachs. {key}")}});
    for down in ["/talk", "/none"] {
        let shop = Shop::new().await;
        shop.holds(1);
        shop.desk_of(1);
        let record = format!("claude/projects/p/{}.jsonl", Id::from_u128(1));
        let record = shop.desk.bench.home.0.join(record);
        let before = fs::read_to_string(&record).unwrap();
        fs::write(&record, format!("{before}not json\n{words}\n")).unwrap();
        let (mut child, _) = listener(&shop.desk.bench).await;
        until("the desk", || shop.desk.starts().len() == 1).await;
        shop.says(json!({"leaving":shop.leaving(),"down":down}));
        shop.desk.news.notify_one();
        until("the departure", || !shop.left().is_empty()).await;
        child.kill().await.unwrap();
        let calls = shop.desk.mock.calls.lock().unwrap();
        let at = |end: &str| calls.iter().position(|c| c.target.ends_with(end));
        let (talk, left) = (at("/runner/talk").unwrap(), at("/runner/left").unwrap());
        assert!(talk < left);
        let said = calls[talk].json();
        assert_eq!(said["issue"], json!(ISSUE));
        assert_eq!(said["keys"], 1);
        let all = said["steps"].to_string();
        assert!(
            all.contains("The colour is called Lachs. [key removed]"),
            "{all}"
        );
        // Neither what Zack said to it, nor the key, in anything that left this computer.
        assert!(!all.contains("write its Stand"), "{all}");
        assert!(
            calls
                .iter()
                .all(|c| !String::from_utf8_lossy(&c.body).contains(&key))
        );
    }
}
/// In one window a person talks about something else, then about another issue, then about this one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_gives_away_only_what_is_about_the_issue() {
    let shop = Shop::new().await;
    shop.desk_of(1);
    let record = format!("claude/projects/p/{}.jsonl", Id::from_u128(1));
    let record = shop.desk.bench.home.0.join(record);
    let says = |id: &str, before: Value, text: &str| {
        let line = json!({"type":"user","uuid":id,"parentUuid":before,"sessionId":"x",
            "timestamp":chrono::Utc::now(),"message":{"role":"user","content":text}});
        let old = fs::read_to_string(&record).unwrap();
        fs::write(&record, format!("{old}{line}\n")).unwrap();
    };
    let other = Id::from_u128(77);
    // It had this issue once before. Taken on anew, it begins anew.
    shop.takes(1, ISSUE, "2").await;
    says("a", Value::Null, "Private");
    shop.takes(1, other, "3").await;
    says("b", json!("a"), "The other issue");
    shop.takes(1, ISSUE, "7").await;
    says("c", json!("b"), "The colour is called Lachs");
    // The same call once more changes nothing, so the issue still begins where it did.
    shop.takes(1, ISSUE, "7").await;
    says("d", json!("c"), "And the door is green");
    let end = |id| {
        shop.desk
            .asks()
            .get(id)
            .unwrap()
            .unwrap()
            .span
            .unwrap()
            .until
    };
    assert!(end(other).is_some() && end(ISSUE).is_none());
    let (mut child, _) = listener(&shop.desk.bench).await;
    shop.says(json!({ "leaving": shop.leaving() }));
    shop.desk.news.notify_one();
    until("the departure", || !shop.left().is_empty()).await;
    child.kill().await.unwrap();
    let said = shop.desk.mock.to("/api/v1/runner/talk").pop().unwrap();
    let said = said.json()["steps"].to_string();
    for text in ["The colour is called Lachs", "And the door is green"] {
        assert!(said.contains(text), "{said}");
    }
    assert!(
        !said.contains("Private") && !said.contains("The other issue"),
        "{said}"
    );
    assert_eq!(shop.left()[0]["talk"], true);
}
/// The server is slow only with the conversation.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_waits_for_a_slow_conversation() {
    let shop = Shop::new().await;
    shop.holds(1);
    shop.desk_of(1);
    fs::write(shop.repo.join("file"), "two").unwrap();
    let mut leaving = shop.leaving();
    leaving[0]["person"] = json!("Mara");
    let (mut child, _) = listener(&shop.desk.bench).await;
    shop.says(json!({"leaving":leaving,"hangs":"/talk"}));
    shop.desk.news.notify_one();
    let asked = || !shop.desk.mock.to("/api/v1/runner/talk").is_empty();
    until("the conversation", asked).await;
    let begun = std::time::Instant::now();
    until("the departure", || !shop.left().is_empty()).await;
    assert!(begun.elapsed() < Duration::from_secs(8));
    child.kill().await.unwrap();
    let left = &shop.left()[0];
    assert!(left["talk"] == false && left["commit"].is_string());
    let said = shop.comments();
    assert!(
        said[0].ends_with("The conversation is not with it."),
        "{said:?}"
    );
}
/// Somebody else may have the issue soon. It waits for the server and goes on or ends by what that
/// says then. Without a listener nobody could ask, so then it ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_waits_when_its_computer_gives_no_sign() {
    for (there, ours) in [(true, true), (true, false), (false, true)] {
        let shop = Shop::new().await;
        let home = shop.desk.bench.home.0.clone();
        // It writes all the time, by itself and through what it started.
        let script = "#!/bin/sh\necho \"$*\" >> '{home}/starts'\nenv -u ZACK_RUN sh -c 'while :; do echo x >> \"{home}/writes\"; sleep 0.1; done' &\nwhile :; do echo y >> '{home}/writes'; sleep 0.1; done\n";
        let program = home.join("bin/claude");
        fs::remove_file(&program).unwrap();
        fs::write(
            &program,
            script.replace("{home}", &home.display().to_string()),
        )
        .unwrap();
        chmod(&program, 0o755);
        let (mut child, _) = listener(&shop.desk.bench).await;
        shop.starts(Value::Null).await;
        let run = || -> Option<Value> {
            let run = fs::read(shop.place().join("run.json")).ok()?;
            serde_json::from_slice(&run).ok()
        };
        until("the client", || {
            run().is_some_and(|run| run["open"] == true)
        })
        .await;
        let client = run().unwrap()["client"].as_str().unwrap().to_owned();
        let size = || fs::metadata(home.join("writes")).unwrap().len();
        let writes = async || {
            let before = size();
            tokio::time::sleep(Duration::from_secs(2)).await;
            size() > before
        };
        child.kill().await.unwrap();
        // A listener that is only started again finds it at work.
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(writes().await);
        if there {
            // From here on the server hears nothing.
            *shop.desk.old.lock().unwrap() = Some("session_id");
            (child, _) = listener(&shop.desk.bench).await;
        }
        let alive = shop.profile().join("alive");
        let at: i64 = fs::read_to_string(&alive).unwrap().parse().unwrap();
        fs::write(&alive, (at - 181).to_string()).unwrap();
        let held = shop.profile().join("held");
        until("the guard", || held.exists()).await;
        // The note is there first. On a busy computer the signal takes a moment.
        let mut tries = 0;
        while writes().await {
            tries += 1;
            assert!(tries < 5, "it goes on");
        }
        assert!(!there || zack_cli::seat::runs(&client));
        if there {
            // Longer than a listener may be gone.
            tokio::time::sleep(Duration::from_secs(12)).await;
            assert!(!writes().await && zack_cli::seat::runs(&client));
            // A sign alone is no answer: the issue can be somewhere else since then.
            if !ours {
                let mut known = shop.known("run:other");
                known["mine"] = json!(false);
                shop.says(json!({ "known": known }));
            }
            *shop.desk.old.lock().unwrap() = None;
            shop.desk.news.notify_one();
        } else {
            until("the end", || !zack_cli::seat::runs(&client)).await;
            assert!(!writes().await && run().is_some());
            (child, _) = listener(&shop.desk.bench).await;
        }
        if there && ours {
            until("the word", || !held.exists()).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert!(writes().await && zack_cli::seat::runs(&client));
            shop.says(json!({ "known": Value::Null }));
            shop.desk.news.notify_one();
        }
        until("the end", || !zack_cli::seat::runs(&client)).await;
        until("the end of the run", || run().is_none()).await;
        child.kill().await.unwrap();
        until("the end of the guard", || !held.exists()).await;
        assert!(!writes().await);
        let cards = shop.cards();
        assert_eq!(cards.len(), usize::from(!there), "{cards:?}");
        assert!(
            cards
                .iter()
                .all(|card| card.contains("nothing was left there"))
        );
        assert_eq!(shop.desk.starts().len(), 1);
    }
}

/// The file is there and may run, and what it needs is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_client_took_nothing_over() {
    let shop = Shop::new().await;
    let commit = git(&shop.repo, "rev-parse HEAD");
    let files = json!({"commit":commit,"by":"Other","at":"2026-01-02T03:04:05Z"});
    let handed = json!({"from":"Other","noted":true,"files":files});
    let bin = shop.repo.with_file_name("bin");
    fs::rename(bin.join("claude"), bin.join("away")).unwrap();
    fs::write(bin.join("claude"), "#!/gone/interpreter\n").unwrap();
    chmod(&bin.join("claude"), 0o755);
    let (mut child, _) = listener(&shop.desk.bench).await;
    shop.starts(handed.clone()).await;
    until("a card", || !shop.cards().is_empty()).await;
    assert!(shop.cards()[0].contains("It did not start"));
    assert!(shop.comments().is_empty());
    assert!(shop.desk.mock.to("/api/v1/runner/arrived").is_empty());
    until("the end", || !shop.place().join("run.json").exists()).await;
    // It is repaired, and the same files are in the same folder.
    fs::rename(bin.join("away"), bin.join("claude")).unwrap();
    shop.starts(handed).await;
    until("the word", || !shop.comments().is_empty()).await;
    child.kill().await.unwrap();
    assert!(shop.comments()[0].starts_with("Taken over from Other"));
    assert!(shop.desk.starts()[0].contains("branch zack/z-5,"));
}

/// The one who gets it reads that something is missing, and where the rest is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whoever_gets_a_part_reads_that_it_is_one() {
    for (person, part) in [(true, false), (true, true), (false, true), (false, false)] {
        let shop = Shop::new().await;
        shop.holds(1);
        shop.desk_of(1);
        fs::write(shop.repo.join("file"), "two").unwrap();
        if part {
            fs::write(shop.repo.join(".env.example"), "x").unwrap();
        }
        let mut leaving = shop.leaving();
        leaving[0]["person"] = if person { json!("Mara") } else { Value::Null };
        shop.says(json!({ "leaving": leaving }));
        let (mut child, _) = listener(&shop.desk.bench).await;
        until("the departure", || !shop.left().is_empty()).await;
        child.kill().await.unwrap();
        let commit = shop.left()[0]["commit"].as_str().unwrap().to_owned();
        let has = git(&shop.repo, &format!("ls-tree --name-only {commit}"));
        assert!(!has.contains(".env.example"));
        let said = shop.comments();
        match (person, part) {
            (false, false) => assert!(said.is_empty()),
            (true, false) => assert_eq!(
                said,
                ["All files are on the branch zack/z-5. The conversation goes along: 1 step."]
            ),
            (_, true) => {
                let start =
                    format!("Part of the files is on the branch zack/z-5, commit {commit}.");
                assert!(said[0].starts_with(&start), "{said:?}");
            }
        }
    }
}

/// The person named another clone, and has not allowed it in the browser yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn work_goes_on_in_the_folder_that_the_server_names() {
    for allowed in [false, true] {
        let shop = Shop::new().await;
        let other = shop.repo.with_file_name("second");
        git(shop.repo.parent().unwrap(), "clone -q origin second");
        let mut consent: Value =
            serde_json::from_slice(&fs::read(shop.profile().join("consent.json")).unwrap())
                .unwrap();
        consent["more"] = json!([[PROJECT, other]]);
        shop.write("consent.json", &consent, &shop.profile());
        let folder = if allowed { &other } else { &shop.repo };
        let (mut task, mut known) = (shop.task(Value::Null), shop.known(""));
        (task["folder"], known["folder"]) = (json!(folder), json!(folder));
        shop.says(json!({"issues":[task],"then":known}));
        let (mut child, _) = listener(&shop.desk.bench).await;
        until("the client", || !shop.desk.starts().is_empty()).await;
        child.kill().await.unwrap();
        let name = folder.file_name().unwrap().to_string_lossy();
        assert!(folder.with_file_name(format!("{name}.zack/z-5")).exists());
    }
}

/// It was packed and then the power failed. Meanwhile the person switched this computer off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_packed_needs_a_yes_to_go() {
    let shop = Shop::new().await;
    shop.holds(1);
    let commit = git(&shop.repo, "rev-parse HEAD");
    let packed = |ask: &mut zack_cli::asks::Ask| {
        ask.stand = true;
        ask.leaves = Some(zack_cli::asks::Leaves {
            since: chrono::Utc::now(),
            gone: false,
            told: true,
            out: Some(zack_cli::asks::Out {
                commit: Some(commit.clone()),
                noted: true,
                branch: None,
                words: None,
            }),
        });
    };
    shop.desk.asks().change(ISSUE, packed).unwrap();
    shop.says(json!({"on":false,"leaving":shop.leaving()}));
    let (mut child, _) = listener(&shop.desk.bench).await;
    until("the departure", || !shop.left().is_empty()).await;
    child.kill().await.unwrap();
    assert_eq!(shop.left()[0]["commit"], Value::Null);
    assert!(shop.cards()[0].contains("did not allow this folder"));
    assert_eq!(git(&shop.repo, "ls-remote origin refs/heads/zack/*"), "");
}
#[path = "resume.rs"]
mod resume;
