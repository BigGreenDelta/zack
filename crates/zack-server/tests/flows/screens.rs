//! An agent on one computer looks at the screen of another one and works there: real listeners, the real server and
//! its relay between them, `zack mcp` as an agent client starts it, and a person in a terminal. What sees the screen is
//! a stand-in here. `a_real_program_is_used_over_the_road` has the real one, a real display and a real program.
use super::*;
use std::os::unix::fs::PermissionsExt;
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout};

/// Speaks MCP like `cua-driver` and has one program with one field. It writes down what reaches it.
const DRIVER: &str = r#"#!/usr/bin/env python3
import json, os, sys, time
note = open(__file__ + ".log", "a", buffering=1)
note.write(json.dumps({"pid": os.getpid(), "args": sys.argv[1:], "env": sorted(k for k in os.environ if k.startswith("ZACK_"))}) + "\n")
field = ""
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    if m["method"] == "initialize":
        r = {"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "stand-in", "version": "0"}}
    else:
        call = m["params"]
        note.write(json.dumps(call) + "\n")
        a = call["arguments"]
        for act in a.get("actions", []):
            field = act.get("type", {}).get("value", field)
        if a.get("query") == "slow":
            time.sleep(60)
        text = "7 Editor" if call["name"] == "apps" else "view 1\n0 text field: " + field
        r = {"content": [{"type": "text", "text": text}]}
        if call["name"] == "computer":
            r["content"].append({"type": "image", "data": "iVBOR" + "A" * 40000, "mimeType": "image/jpeg"})
        r["_meta"] = {"inner": 1}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"#;

/// `zack mcp`, as the client of an agent runs it.
struct Agent {
    to: ChildStdin,
    from: Lines<BufReader<ChildStdout>>,
    count: u64,
    _child: Child,
}
impl Agent {
    async fn of(computer: &Computer) -> Self {
        let mut command = computer.cli.command(&["mcp"]).await;
        let mut child = command
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut it = Self {
            to: child.stdin.take().unwrap(),
            from: BufReader::new(child.stdout.take().unwrap()).lines(),
            count: 0,
            _child: child,
        };
        let hello = json!({"protocolVersion":"2025-06-18","capabilities":{},
            "clientInfo":{"name":"test-agent","version":"1"}});
        it.ask("initialize", hello).await;
        it
    }
    async fn send(&mut self, method: &str, params: Value) {
        self.count += 1;
        let line = json!({"jsonrpc":"2.0","id":self.count,"method":method,"params":params});
        let line = format!("{line}\n");
        self.to.write_all(line.as_bytes()).await.unwrap();
    }
    async fn answer(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(100), self.from.next_line()).await;
        let line = line.expect("an answer").unwrap().unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(answer["id"], self.count);
        answer["result"].clone()
    }
    async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.send(method, params).await;
        self.answer().await
    }
    /// The client cancels the call that waits. It gets no answer.
    async fn gives_up(&mut self) {
        let line = json!({"jsonrpc":"2.0","method":"notifications/cancelled",
            "params":{"requestId":self.count}});
        let line = format!("{line}\n");
        self.to.write_all(line.as_bytes()).await.unwrap();
    }
    async fn state(&mut self, name: &str) -> String {
        let list = json!({"name":"zack_read","arguments":{"op":"screen.list"}});
        let list = self.ask("tools/call", list).await;
        let list: Value = serde_json::from_str(text(&list["content"][0]["text"])).unwrap();
        let all = list["data"]["computers"].as_array().unwrap().clone();
        let one = all.iter().find(|c| c["name"] == name);
        text(&one.unwrap_or_else(|| panic!("{list}"))["state"]).to_owned()
    }
    async fn until(&mut self, name: &str, state: &str) {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let now = self.state(name).await;
            if now == state {
                return;
            }
            assert!(Instant::now() < until, "{name} is {now} and not {state}");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    fn call(on: &str, job: &str, tool: &str, args: &Value) -> Value {
        json!({"name":"zack_write","arguments":{"op":"screen.use",
            "input":{"on":on,"job":job,"tool":tool,"args":args}}})
    }
    async fn uses(&mut self, on: &str, job: &str, tool: &str, args: Value) -> Value {
        self.ask("tools/call", Self::call(on, job, tool, &args))
            .await
    }
    /// The words of a call that failed.
    async fn fails(&mut self, on: &str, job: &str, tool: &str, args: Value) -> String {
        let said = self.uses(on, job, tool, args).await;
        assert_eq!(said["isError"], true, "{job}, {tool}: {said}");
        text(&said["content"][0]["text"]).to_owned()
    }
}
fn words(result: &Value) -> &str {
    assert_ne!(result["isError"], true, "{result}");
    text(&result["content"][0]["text"])
}

impl Computer {
    /// Starts its listener again, where a program finds a screen.
    async fn with_screen(&mut self, stack: &Stack, env: &[(&str, &str)]) {
        // It may be gone already.
        let _ = self.listener.kill().await;
        self.log.lock().unwrap().clear();
        let mut command = self.cli.command(&["daemon", "--foreground"]).await;
        let proxy = stack.env.iter().find(|(name, _)| *name == "HTTPS_PROXY");
        let (name, value) = proxy.unwrap();
        command.env(name, value).envs(env.iter().copied());
        self.listener = command.spawn().unwrap();
        follow(self.listener.stdout.take().unwrap(), self.log.clone());
        follow(self.listener.stderr.take().unwrap(), self.log.clone());
        self.is_up().await;
    }
    /// A person at a terminal of this computer, who presses this once the card is there.
    async fn at_screen(&self, line: &str, keys: &str) -> String {
        self.at_screen_with(line, keys, &[]).await
    }
    async fn at_screen_with(&self, line: &str, keys: &str, env: &[(&str, &str)]) -> String {
        let args: Vec<&str> = line.split(' ').collect();
        let mut command = self.cli.command(&args).await;
        command.envs(env.iter().copied());
        let (mut terminal, screen) = Terminal::start(&command);
        if !keys.is_empty() {
            seen(&screen, "the card", |screen| {
                screen.contains("n and Enter: no.").then_some(())
            })
            .await;
            terminal.press(keys);
        }
        terminal.success().await;
        // The last words are read a moment after the end.
        tokio::time::sleep(Duration::from_millis(300)).await;
        screen.lock().unwrap().clone()
    }
    /// What the app gets as the id of the agent there.
    async fn turn_of(&self, name: &str) -> Value {
        let list = self
            .cli
            .run(&["screen", "say"], "{\"do\":\"list\"}\n")
            .await;
        let list: Value = serde_json::from_slice(&list.stdout).unwrap();
        let all = list["computers"].as_array().unwrap();
        let one = all.iter().find(|c| c["name"] == name).unwrap();
        one["screen"]["turn"]["id"].clone()
    }
    async fn turns_on(&self, env: &[(&str, &str)]) {
        let said = self.at_screen_with("screen on", "", env).await;
        assert!(said.contains("may ask for the screen"), "{said}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_uses_the_screen_of_another_computer() {
    let mut stack = Stack::new().await;
    let mut a = Computer::first(&stack).await;
    let mut b = a.add(&stack, "b", false).await;
    let place = Temp::new();
    let driver = place.0.join("driver");
    fs::write(&driver, DRIVER).unwrap();
    fs::set_permissions(&driver, fs::Permissions::from_mode(0o755)).unwrap();
    let driver = driver.to_str().unwrap();
    let env = [
        ("ZACK_TEST_SCREEN_DRIVER", driver),
        // Nobody listens there, so nobody reads Escape. The stand-in does not care.
        ("DISPLAY", "127.0.0.1:99"),
    ];
    a.with_screen(&stack, &env).await;
    b.with_screen(&stack, &env).await;
    let reached = || fs::read_to_string(format!("{driver}.log")).unwrap_or_default();
    let mut agent = Agent::of(&a).await;

    // The helper that adds a computer allows agents there. Without that nothing is open.
    b.at_screen("computer agents off", "").await;
    // Closed until a person says otherwise.
    assert_eq!(agent.state("b").await, "off");
    let no = agent.fails("b", "Look", "apps", json!({})).await;
    assert!(no.contains("b lets no agents in"), "{no}");
    // An agent has no terminal.
    let no = b.cli.run(&["screen", "on"], "").await;
    assert!(show(&no.stderr).contains("Only a person can"));
    b.turns_on(&env).await;
    // The switch for every work of an agent there counts for the screen too, with the same words.
    let no = agent.fails("b", "Look", "apps", json!({})).await;
    assert!(
        no.contains("b lets no agents in") && no.contains("zack computer agents on"),
        "{no}"
    );
    // Nothing is offered that a call would not get.
    assert_eq!(agent.state("b").await, "off");
    b.at_screen("computer agents on", "").await;
    agent.until("b", "free").await;

    // The person at the first computer lets it look, and nothing else.
    let job = "Read the open letter";
    agent
        .send("tools/call", Agent::call("b", job, "apps", &json!({})))
        .await;
    seen_in_list(&a, "asks for it").await;
    assert_eq!(reached(), "", "nothing runs before the yes");
    let card = a.at_screen("screen allow b", "\r").await;
    assert!(
        card.contains(job) && card.contains("test-agent") && card.contains("may look there now"),
        "{card}"
    );
    assert_eq!(words(&agent.answer().await), "7 Editor");
    let no = agent
        .fails("b", job, "apps", json!({"launch":"Editor"}))
        .await;
    assert!(no.contains("look here and nothing else"), "{no}");
    let no = agent
        .fails(
            "b",
            job,
            "computer",
            json!({"view":1,"actions":[{"key":"enter"}]}),
        )
        .await;
    assert!(no.contains("look here and nothing else"), "{no}");
    assert!(!reached().contains("launch") && !reached().contains("actions"));
    let seen = agent.uses("b", job, "computer", json!({})).await;
    assert!(words(&seen).starts_with("view 1"));
    // The picture arrives as one, whole, and in no file on the way.
    let picture = &seen["content"][1];
    assert_eq!(
        (text(&picture["type"]), text(&picture["data"]).len()),
        ("image", 40_005)
    );
    assert!(seen.get("_meta").is_none());
    for computer in [&a, &b] {
        for file in files_below(&computer.cli.home.0) {
            let bytes = fs::read(&file).unwrap_or_default();
            assert!(!show(&bytes).contains("iVBORAAAA"), "{}", file.display());
        }
        assert!(!computer.log.lock().unwrap().contains("iVBOR"));
    }
    // Nothing of Zack's is in reach of the program that sees the screen.
    let started: Value = serde_json::from_str(reached().lines().next().unwrap()).unwrap();
    assert_eq!(started["env"], json!([]), "{started}");
    assert!(!started["args"].to_string().contains("foreground"));

    // Another job is another question. The yes to the first one is gone with it.
    let job = "Read the calendar";
    agent
        .send("tools/call", Agent::call("b", job, "apps", &json!({})))
        .await;
    seen_in_list(&a, "asks for it").await;
    let list = a.says(&["screen", "list"]).await;
    assert!(
        list.contains(job) && !list.contains("Read the open letter"),
        "{list}"
    );
    let card = a.at_screen("screen allow b", "\r").await;
    assert!(card.contains("may look there now"), "{card}");
    assert_eq!(words(&agent.answer().await), "7 Editor");
    let started = reached();
    let started = started.lines().rfind(|line| line.contains("\"pid\""));
    let started: Value = serde_json::from_str(started.unwrap()).unwrap();

    // Stop ends it in the middle of a call, with the program.
    let slow = json!({"query":"slow"});
    agent
        .send("tools/call", Agent::call("b", job, "computer", &slow))
        .await;
    while !reached().contains("slow") {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let began = Instant::now();
    b.says(&["screen", "stop"]).await;
    let over = agent.answer().await;
    assert!(began.elapsed() < Duration::from_secs(5));
    assert!(over.to_string().contains("stopped this"), "{over}");
    let process = format!("/proc/{}/stat", started["pid"]);
    let until = Instant::now() + Duration::from_secs(5);
    while fs::read_to_string(&process).is_ok_and(|s| !s.contains(") Z")) {
        assert!(Instant::now() < until, "it still runs");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // And nobody is asked again at once.
    let no = agent.fails("b", job, "apps", json!({})).await;
    assert!(no.contains("stopped this"), "{no}");
    tokio::time::sleep(Duration::from_secs(4)).await;

    // The second job may act.
    let job = "Write the answer";
    agent
        .send("tools/call", Agent::call("b", job, "apps", &json!({})))
        .await;
    seen_in_list(&a, "asks for it").await;
    let card = a.at_screen("screen allow b --hours 8", "a\r").await;
    assert!(card.contains("may act there now"), "{card}");
    assert_eq!(words(&agent.answer().await), "7 Editor");
    let typed = json!({"view":1,"actions":[{"type":{"row":0,"value":"Dear Ada"}}]});
    let typed = agent.uses("b", job, "computer", typed).await;
    assert!(words(&typed).contains("text field: Dear Ada"), "{typed}");

    // Now no yes counts that may come from there: not for its own doors, and not in a browser. A phone is somewhere else.
    for line in [
        format!("computer allow {}", a.name()),
        "computer open".into(),
        "screen on".into(),
    ] {
        let refused = b.at_screen(&line, "").await;
        assert!(
            refused.contains("An agent uses this computer now"),
            "{line}: {refused}"
        );
    }
    let label = |label: &'static str| {
        sqlx::query(
            "UPDATE connections SET device_label=$2 WHERE workspace_id=$1 AND client_id='zack-web'",
        )
        .bind(stack.ws)
        .bind(label)
        .execute(&stack.pool)
    };
    label("Browser on Linux").await.unwrap();
    let refused = stack.says_yes("X11; Linux x86_64").await;
    assert!(
        refused.contains("An agent uses this computer now"),
        "{refused}"
    );
    // One that only pretends to be a phone does not count either.
    let refused = stack.says_yes("iPhone").await;
    assert!(
        refused.contains("An agent uses this computer now"),
        "{refused}"
    );
    label("Browser on a phone").await.unwrap();
    // The agent could have made this sign-in and called it a phone.
    let signed_in = |minutes: i32| {
        sqlx::query(
            "UPDATE connections SET created_at=now()-make_interval(mins=>$2) WHERE workspace_id=$1 AND client_id='zack-web'",
        )
        .bind(stack.ws)
        .bind(minutes)
        .execute(&stack.pool)
    };
    signed_in(0).await.unwrap();
    let refused = stack.says_yes("iPhone").await;
    assert!(
        refused.contains("An agent uses this computer now"),
        "{refused}"
    );
    signed_in(60).await.unwrap();
    let phone = stack.says_yes("iPhone").await;
    assert!(
        !phone.contains("An agent uses this computer now"),
        "{phone}"
    );

    // Every browser can stop it.
    let page = stack.page_of_computers().await;
    assert!(
        page.contains("uses the screen") && page.contains(job),
        "{page}"
    );
    stack.stops(&page).await;
    // The word goes from the browser over the server to that computer.
    let until = Instant::now() + Duration::from_secs(3);
    while b.says(&["screen", "list"]).await.contains(job) {
        assert!(Instant::now() < until, "a stop in a browser takes too long");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let over = agent.fails("b", job, "computer", json!({})).await;
    assert!(over.contains("stopped this"), "{over}");
    agent.until("b", "free").await;
    let log = b.says(&["computer", "log"]).await;
    assert!(
        log.contains("uses the screen of this computer") && !log.contains(job),
        "{log}"
    );
    let audited: Vec<String> = sqlx::query_scalar(
        "SELECT op FROM audit_events WHERE workspace_id=$1 AND op LIKE 'screen.%' ORDER BY sync_seq",
    )
    .bind(stack.ws)
    .fetch_all(&stack.pool)
    .await
    .unwrap();
    assert_eq!(
        audited,
        [
            "screen.look",
            "screen.end",
            "screen.look",
            "screen.end",
            "screen.act",
            "screen.stop",
            "screen.end"
        ]
    );

    // Its person reads later who it was, from where, at which computer and how it ended. Nobody else does.
    let page = stack.page_of_computers().await;
    let (_, history) = page.split_once("What agents did at your screens").unwrap();
    for word in [
        format!("test-agent on {}, at the screen of b", a.name()),
        "asked for the screen".into(),
        "may look now".into(),
        "may look and act now".into(),
        "a person stopped it".into(),
    ] {
        assert!(history.contains(&word), "{word}: {history}");
    }
    for secret in [job, "Read the open letter", "Dear Ada"] {
        assert!(!page.contains(secret), "{secret}");
    }
    sqlx::query(
        "INSERT INTO actors(workspace_id,name,handle,kind,role,verified_email)
         VALUES($1,'noor','noor','human','member','noor@example.test')",
    )
    .bind(stack.ws)
    .execute(&stack.pool)
    .await
    .unwrap();
    let session = stack.session("noor@example.test").await;
    let theirs = std::mem::replace(&mut stack.cookie, session);
    let page = stack.page_of_computers().await;
    assert!(
        page.contains("None yet") && !page.contains("test-agent"),
        "{page}"
    );
    stack.cookie = theirs;
    let log = a.says(&["computer", "log"]).await;
    assert!(
        log.contains("test-agent: went from here and asked for the screen there"),
        "{log}"
    );

    // An old no or stop does not hit the next one.
    tokio::time::sleep(Duration::from_secs(4)).await;
    let first = Agent::call("b", "First job", "apps", &json!({}));
    agent.send("tools/call", first).await;
    seen_in_list(&a, "First job").await;
    let old = a.turn_of("b").await;
    // Its client gives up on the call. The card goes, and nothing of it runs.
    let ran = reached();
    agent.gives_up().await;
    let until = Instant::now() + Duration::from_secs(10);
    while a.says(&["screen", "list"]).await.contains("First job") {
        assert!(Instant::now() < until, "the card stays");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(reached(), ran);
    let job = "Second job";
    agent
        .send("tools/call", Agent::call("b", job, "apps", &json!({})))
        .await;
    seen_in_list(&a, job).await;
    let say = json!({"do":"stop","on":"b","id":old}).to_string() + "\n";
    let late = a.cli.run(&["screen", "say"], &say).await;
    assert!(show(&late.stderr).contains("over already"), "{late:?}");
    assert!(a.says(&["screen", "list"]).await.contains(job));
    a.at_screen("screen allow b", "a\r").await;
    assert_eq!(words(&agent.answer().await), "7 Editor");

    // The computer of the agent is gone in the middle of an act. The other one waits for nobody: the program ends,
    // and the next agent asks again.
    let slow = json!({"query":"slow"});
    let running = || reached().matches("slow").count();
    let before = running();
    agent
        .send("tools/call", Agent::call("b", job, "computer", &slow))
        .await;
    while running() == before {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let all = reached();
    let started = all.lines().rfind(|line| line.contains("\"pid\"")).unwrap();
    let started: Value = serde_json::from_str(started).unwrap();
    let process = format!("/proc/{}/stat", started["pid"]);
    // `zack mcp` starts one again only where one ran. That one would not find the stand-in.
    let ran = files_below(&a.cli.home.0);
    for lock in ran.iter().filter(|file| file.ends_with("daemon.lock")) {
        fs::remove_file(lock).unwrap();
    }
    a.listener.kill().await.unwrap();
    let until = Instant::now() + Duration::from_secs(12);
    while fs::read_to_string(&process).is_ok_and(|s| !s.contains(") Z")) {
        assert!(Instant::now() < until, "it goes on without a line");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!b.says(&["screen", "list"]).await.contains(job));
    let lost = agent.answer().await.to_string();
    assert!(
        lost.contains("Look at the screen first") && !lost.contains("again to go on"),
        "{lost}"
    );
    a.with_screen(&stack, &env).await;
    agent.until("b", "free").await;
    agent
        .send("tools/call", Agent::call("b", job, "apps", &json!({})))
        .await;
    seen_in_list(&a, "asks for it").await;
    b.says(&["screen", "no"]).await;
    assert!(agent.answer().await.to_string().contains("said no"));

    // From one that may not come here an agent cannot even ask.
    a.turns_on(&env).await;
    a.at_screen("computer agents on", "").await;
    let mut other = Agent::of(&b).await;
    let name = a.name();
    let no = other.fails(&name, "Look around", "apps", json!({})).await;
    assert!(no.contains("does not let b in"), "{no}");
    // Without the switch for agents the next one stands before the same door again.
    b.at_screen("computer agents off", "").await;
    agent.until("b", "off").await;
    let no = agent.fails("b", "Look again", "apps", json!({})).await;
    assert!(no.contains("b lets no agents in"), "{no}");
}
/// Waits until `zack screen list` on this computer shows it.
async fn seen_in_list(computer: &Computer, what: &str) {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let list = computer.says(&["screen", "list"]).await;
        if list.contains(what) {
            return;
        }
        assert!(Instant::now() < until, "{list}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
fn files_below(folder: &Path) -> Vec<PathBuf> {
    let mut all = vec![];
    for entry in fs::read_dir(folder).unwrap().flatten() {
        match entry.file_type().unwrap() {
            kind if kind.is_dir() => all.extend(files_below(&entry.path())),
            kind if kind.is_file() => all.push(entry.path()),
            _ => {}
        }
    }
    all
}
impl Stack {
    /// Sends a form that lets an agent do more, from a browser that calls itself this.
    async fn says_yes(&self, browser: &str) -> String {
        let form = "action=approve&csrf=x";
        let sent = self.http.post(format!("{}/agents", self.origin));
        let sent = sent
            .header("Cookie", &self.cookie)
            .header("Origin", &self.origin)
            .header("User-Agent", format!("Mozilla/5.0 ({browser})"))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form);
        sent.send().await.unwrap().text().await.unwrap()
    }
    async fn page_of_computers(&self) -> String {
        let page = self.http.get(format!("{}/computers", self.origin));
        let page = page.header("Cookie", &self.cookie).send().await.unwrap();
        page.text().await.unwrap()
    }
    async fn stops(&self, page: &str) {
        let turn = &page[page.find("name=\"turn\"").unwrap()..];
        let turn = after(turn, "value=\"").unwrap();
        let before = &page[..page.find("name=\"turn\"").unwrap()];
        let last = |name: &str| {
            let at = before.rfind(&format!("name=\"{name}\"")).unwrap();
            let value = &before[at..];
            let value = &value[value.find("value=\"").unwrap() + 7..];
            value[..value.find('"').unwrap()].to_owned()
        };
        let turn = turn.split('"').next().unwrap();
        let form = format!(
            "action=stop&csrf={}&computer={}&turn={turn}",
            last("csrf"),
            last("computer")
        );
        let sent = self.http.post(format!("{}/computers", self.origin));
        let sent = sent
            .header("Cookie", &self.cookie)
            .header("Origin", &self.origin)
            // Also from a computer that an agent uses.
            .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64)")
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form);
        let sent = sent.send().await.unwrap();
        assert_eq!(sent.status(), 303, "{}", sent.text().await.unwrap());
    }
}

/// Needs a display, a session bus with accessibility, `mousepad` and the network, so CI starts it by name:
/// scripts/screen-test.sh.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display and a program on it"]
async fn a_real_program_is_used_over_the_road() {
    let stack = Stack::new().await;
    let a = Computer::first(&stack).await;
    let mut b = a.add(&stack, "b", false).await;
    let names = ["DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS"];
    let env: Vec<(&str, String)> = names
        .iter()
        .filter_map(|name| Some((*name, std::env::var(name).ok()?)))
        .collect();
    let env: Vec<(&str, &str)> = env.iter().map(|(n, v)| (*n, &**v)).collect();
    b.with_screen(&stack, &env).await;
    b.turns_on(&env).await;
    b.at_screen("computer agents on", "").await;
    let mut agent = Agent::of(&a).await;
    agent.until("b", "free").await;

    let job = "Write a line in the editor";
    let launch = json!({"launch":"mousepad"});
    agent
        .send("tools/call", Agent::call("b", job, "apps", &launch))
        .await;
    seen_in_list(&a, "asks for it").await;
    let card = a.at_screen("screen allow b", "a\r").await;
    assert!(card.contains("may act there now"), "{card}");
    println!("opened: {}", words(&agent.answer().await));
    let line = "Zack was here over the road";
    let mut read = String::new();
    for _ in 0..10 {
        let seen = agent.uses("b", job, "computer", json!({})).await;
        let all = seen["content"].as_array().unwrap();
        read = text(&all[0]["text"]).to_owned();
        println!("sees: {read}");
        if seen["isError"] == true {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        if read.contains(line) {
            let picture = all
                .iter()
                .find(|b| b["type"] == "image")
                .expect("a picture");
            assert!(text(&picture["data"]).len() > 1000);
            break;
        }
        let Some(view) = view_of(&seen) else { continue };
        let act = json!({"view":view,"actions":[{"insert":line}],"wait_ms":1000});
        let done = agent.uses("b", job, "computer", act).await;
        println!("typed: {}", done["content"][0]["text"]);
    }
    assert!(read.contains(line), "{read}");

    // A person at that computer presses Escape twice.
    for _ in 0..2 {
        let mut press = Command::new("xdotool");
        press.args(["keydown", "Escape", "sleep", "0.1", "keyup", "Escape"]);
        assert!(press.status().await.unwrap().success());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let over = agent.fails("b", job, "computer", json!({})).await;
    assert!(over.contains("pressed Escape twice"), "{over}");
}
/// The number that the next actions have to name.
fn view_of(seen: &Value) -> Option<u64> {
    let text = text(&seen["content"][0]["text"]);
    let digits = text[text.find("view")? + 4..].trim_start_matches(|c: char| !c.is_ascii_digit());
    let end = digits.find(|c: char| !c.is_ascii_digit());
    digits[..end.unwrap_or(digits.len())].parse().ok()
}
