//! The computers of a person reach each other: two real listeners in homes of their own, the real
//! server between them, and the `ssh` of this system. Neither listener has a way but the relay.
use super::*;
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    net::IpAddr,
};
use tokio::io::{AsyncReadExt, AsyncWrite};
use zack_cli::road::{net, trust};
use zack_proto::road::{Belongs, Key};

const JOINED: &str = "ZACK_COMPUTER_LINE";

/// An installation with its listener.
struct Computer {
    cli: Cli,
    listener: Child,
    log: Log,
}
/// `zack computer add` in a terminal, with a person in front of it.
struct Line {
    code: String,
    key: String,
    adding: Terminal,
    screen: Log,
}
/// A program in a terminal of its own, with a person in front of it.
pub(super) struct Terminal {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    keys: Arc<Mutex<Box<dyn Write + Send>>>,
    _screen: Box<dyn portable_pty::MasterPty + Send>,
}
impl Terminal {
    pub(super) fn start(command: &Command) -> (Self, Log) {
        let size = portable_pty::PtySize {
            rows: 60,
            cols: 500,
            ..Default::default()
        };
        let pair = portable_pty::native_pty_system().openpty(size).unwrap();
        let command = command.as_std();
        let mut line = portable_pty::CommandBuilder::new(command.get_program());
        line.args(command.get_args());
        line.env_clear();
        for (name, value) in command.get_envs() {
            line.env(name, value.unwrap_or_default());
        }
        let child = pair.slave.spawn_command(line).unwrap();
        drop(pair.slave);
        let log = Log::default();
        let keys = Arc::new(Mutex::new(pair.master.take_writer().unwrap()));
        let mut said = pair.master.try_clone_reader().unwrap();
        std::thread::spawn({
            let (log, keys) = (log.clone(), keys.clone());
            move || {
                let (mut all, mut part, mut answered) = (vec![], [0; 4096], false);
                while let Ok(n @ 1..) = said.read(&mut part) {
                    all.extend(&part[..n]);
                    // Windows asks where the cursor is and says nothing before it knows.
                    if !answered && all.windows(4).any(|part| part == b"\x1b[6n") {
                        let _ = held(&keys).write_all(b"\x1b[1;1R");
                        answered = true;
                    }
                    *held(&log) = plain(&String::from_utf8_lossy(&all));
                }
            }
        });
        let it = Self {
            child,
            keys,
            _screen: pair.master,
        };
        (it, log)
    }
    fn press(&self, keys: &str) {
        let mut input = held(&self.keys);
        input.write_all(keys.as_bytes()).unwrap();
        input.flush().unwrap();
    }
    pub(super) async fn success(&mut self) -> bool {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.success();
            }
            assert!(Instant::now() < until, "it does not end");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}
/// What a terminal shows, without the signs that move the cursor. Windows moves it over spaces.
fn plain(said: &str) -> String {
    let (mut out, mut all) = (String::new(), said.chars());
    while let Some(c) = all.next() {
        match c {
            '\r' => {}
            '\x1b' => match all.next() {
                Some('[') => {
                    all.find(|c| ('@'..='~').contains(c));
                    out.push(' ');
                }
                Some(']') => drop(all.find(|c| *c == '\x07')),
                _ => {}
            },
            c => out.push(c),
        }
    }
    out
}
/// The number to compare, once all of the question is there. Only the words before it tell where it is:
/// Windows paints the screen again and jumps to the next line without ending the last one.
fn number(screen: &str) -> Option<String> {
    let rest = screen.split_once("show this number:")?.1;
    let mut words = rest.split_whitespace();
    let number = format!("{} {}", words.next()?, words.next()?);
    let digits = number.bytes().filter(u8::is_ascii_digit).count();
    let whole = number.len() == 7 && digits == 6;
    (whole && rest.contains("n and Enter: no.")).then_some(number)
}
#[test]
fn a_terminal_of_windows_shows_the_number_too() {
    let unix = "show this number:\r\n\r\n    740 229\r\n\r\nEnter: yes.\r\nn and Enter: no.";
    let windows =
        "show this number:\x1b[9;5H740 229\x1b[11;1HEnter: yes.\x1b[12;1Hn and Enter: no.";
    for said in [unix, windows] {
        assert_eq!(number(&plain(said)).as_deref(), Some("740 229"));
        assert_eq!(number(&plain(&said[..said.len() - 1])), None);
    }
}
/// The same in the shell of each system.
fn either(unix: &str, powershell: &str) -> String {
    if cfg!(windows) { powershell } else { unix }.to_owned()
}
/// Says back what it hears.
fn echoes() -> String {
    either(
        "cat",
        "[Console]::OpenStandardInput().CopyTo([Console]::OpenStandardOutput())",
    )
}
impl Line {
    fn both(&self) -> String {
        format!("{} {}", self.code, self.key)
    }
    async fn shows(&self, what: &str) {
        seen(&self.screen, what, |screen| {
            screen.contains(what).then_some(())
        })
        .await;
    }
    /// The number to compare. From here on it waits for a key.
    async fn number(&self) -> String {
        seen(&self.screen, "the number", number).await
    }
}
async fn listen(stack: &Stack, cli: &Cli) -> (Child, Log) {
    let mut command = cli.command(&["daemon", "--foreground"]).await;
    // Whatever wants to leave this computer in secret would knock there.
    let proxy = stack
        .env
        .iter()
        .find(|(name, _)| *name == "HTTPS_PROXY")
        .unwrap();
    let mut listener = command.env(proxy.0, &proxy.1).spawn().unwrap();
    let log = Log::default();
    follow(listener.stdout.take().unwrap(), log.clone());
    follow(listener.stderr.take().unwrap(), log.clone());
    (listener, log)
}
impl Computer {
    /// One that a person signed in before.
    async fn first(stack: &Stack) -> Self {
        let cli = stack.cli("a").await;
        let (listener, log) = listen(stack, &cli).await;
        let it = Self { cli, listener, log };
        it.is_up().await;
        it
    }
    async fn is_up(&self) {
        let until = Instant::now() + Duration::from_secs(30);
        while !held(&self.log).contains("Listening for") {
            let log = held(&self.log).clone();
            assert!(Instant::now() < until, "it does not start: {log}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    /// Runs `zack` in a terminal of its own.
    async fn terminal(&self, args: &[&str]) -> (Terminal, Log) {
        Terminal::start(&self.cli.command(args).await)
    }
    /// What somebody at this computer does, and what they read then.
    async fn person(&self, args: &[&str]) -> String {
        let (mut run, said) = self.terminal(args).await;
        let done = run.success().await;
        // The end of the program can be here before its last words.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let said = held(&said).clone();
        assert!(done, "{args:?}: {said}");
        said
    }
    async fn line(&self, name: &str) -> Line {
        let (adding, screen) = self.terminal(&["computer", "add", "--name", name]).await;
        let find = |screen: &str| {
            let address = after(screen, "curl -fsSL ")?;
            let key = after(screen, "| ZACK_KEY=")?;
            Some((address.rsplit('/').next()?.to_owned(), key))
        };
        let (code, key) = seen(&screen, "the line", find).await;
        Line {
            code,
            key,
            adding,
            screen,
        }
    }
    /// Adds a new computer that was never signed in. `both`: it may come to the others too.
    /// Agents may work there, because these tests have no terminal and count as such.
    async fn add(&self, stack: &Stack, name: &str, both: bool) -> Self {
        self.add_for(stack, name, both, true).await
    }
    async fn add_for(&self, stack: &Stack, name: &str, both: bool, agents: bool) -> Self {
        let mut line = self.line(name).await;
        let (cli, mut joining, log) = join(stack, &line.both()).await;
        let number = line.number().await;
        // Both screens show the same number and the same name.
        assert_eq!(seen(&log, "the question", self::number).await, number);
        assert!(held(&log).contains(&format!("as {name}.")));
        line.shows(&format!("as {name}.")).await;
        line.adding.press(if both { "b\r" } else { "\r" });
        line.shows(&format!("Now press Enter on {name} too.")).await;
        assert!(joining.child.try_wait().unwrap().is_none());
        assert!(
            !stack
                .get("/access")
                .await
                .is(200)
                .body
                .contains(&format!("<b>{name}</b>"))
        );
        joining.press("\r");
        seen(&log, "the question about agents", |log| {
            log.contains("May your agents work here too?").then_some(())
        })
        .await;
        joining.press(if agents { "y\r" } else { "\r" });
        let done = joining.success().await;
        assert!(done, "{}", held(&log));
        // Windows may still paint the last line when the program has ended.
        let way = format!("ssh {name}.zack");
        seen(&log, &way, |log| log.contains(&way).then_some(())).await;
        let (listener, log) = listen(stack, &cli).await;
        line.shows(&format!("{name} is ready.")).await;
        line.shows(&format!("ssh {name}.zack")).await;
        assert!(line.adding.success().await);
        let profile = serde_json::from_slice(&fs::read(cli.profile_path()).unwrap()).unwrap();
        Self {
            cli: Cli { profile, ..cli },
            listener,
            log,
        }
    }
    /// The `ssh` of this system, as this computer set it up.
    async fn ssh(&self, options: &[&str], to: &Self, line: &str) -> Command {
        // Only the environment of the installation. `ssh` hands it to `zack road to`.
        let shape = self.cli.command(&[]).await;
        let mut ssh = Command::new("ssh");
        ssh.env_clear();
        for (name, value) in shape.as_std().get_envs() {
            ssh.env(name, value.unwrap_or_default());
        }
        // It asks the list of accounts for the home, and not `HOME`.
        let config = self.cli.home.0.join(".ssh/config");
        ssh.arg("-F")
            .arg(config)
            .args(["-o", "BatchMode=yes"])
            .args(options);
        ssh.arg(format!("{}.zack", to.name()));
        ssh.args((!line.is_empty()).then_some(line));
        ssh.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        ssh.kill_on_drop(true);
        ssh
    }
    async fn runs(&self, to: &Self, line: &str) -> Output {
        // What `ssh` does goes into a file, so a wait that is too long says where it stopped.
        let steps = self.cli.home.0.join(format!("ssh-{}.log", Id::new_v4()));
        let steps = steps.to_str().unwrap();
        let mut ssh = self.ssh(&["-v", "-E", steps], to, line).await;
        let began = Instant::now();
        // The first one to a new Windows took 19 s on GitHub, and 53 s beside the 50 MB. The next ones took 0.1 s.
        let limit = Duration::from_secs(if cfg!(windows) { 180 } else { 60 });
        let run = tokio::time::timeout(limit, ssh.output()).await;
        println!("{line:.40}: {:?}", began.elapsed());
        run.unwrap_or_else(|_| {
            let steps = fs::read(steps).unwrap_or_default();
            let (here, there) = (held(&self.log), held(&to.log));
            panic!("{line}: {here}\n{there}\n{}", show(&steps))
        })
        .unwrap()
    }
    async fn refused(&self, to: &Self, why: &str) {
        let run = self.runs(to, "echo in").await;
        let said = show(&run.stderr);
        assert!(
            !run.status.success() && run.stdout.is_empty() && said.contains(why),
            "{said}"
        );
    }
    async fn says(&self, args: &[&str]) -> String {
        let run = self.cli.run(args, "").await;
        assert!(run.status.success(), "{args:?}: {}", show(&run.stderr));
        show(&run.stdout)
    }
    /// The file in which this computer keeps whom it lets in.
    fn own(&self) -> Value {
        let file = self.cli.profile_path().with_file_name("road.json");
        serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
    }
    /// How often a word to stop ended all shared folders of this computer.
    fn ends(&self) -> i64 {
        let file = self.cli.profile_path();
        let list = fs::read(file.with_file_name("shares").join("folders.json"));
        let list: Value = list.map_or(Value::Null, |list| serde_json::from_slice(&list).unwrap());
        assert!(list["folders"].as_array().is_none_or(Vec::is_empty));
        list["ends"].as_i64().unwrap_or_default()
    }
    /// The first one gets it with its first line, from what the system is called.
    fn name(&self) -> String {
        let key = trust::public(&self.key()).to_string();
        text(&self.own()["known"][key]["name"]).to_owned()
    }
    fn key(&self) -> SigningKey {
        let secret = zack_proto::road::unhex(text(&self.own()["secret"]));
        SigningKey::from_bytes(&secret.unwrap())
    }
}
/// Pastes a line on a new computer.
async fn join(stack: &Stack, line: &str) -> (Cli, Terminal, Log) {
    let cli = Cli {
        home: Temp::new(),
        profile: Value::Null,
    };
    let args = [
        "connect",
        "--url",
        &stack.origin,
        "--no-daemon",
        "--label",
        "Test-Host",
    ];
    let mut command = cli.command(&args).await;
    let (joining, log) = Terminal::start(command.env(JOINED, line));
    (cli, joining, log)
}
/// Somebody types something in an open shell, and it comes back.
async fn echo(
    input: &mut (impl AsyncWrite + Unpin),
    output: &mut (impl AsyncRead + Unpin),
    word: &str,
) {
    input.write_all(word.as_bytes()).await.unwrap();
    let mut back = vec![0; word.len()];
    let read = output.read_exact(&mut back);
    tokio::time::timeout(Duration::from_secs(125), read)
        .await
        .expect(word)
        .unwrap();
    assert_eq!(back, word.as_bytes());
}
fn sum(bytes: &[u8]) -> String {
    hex::encode(keys::sha256(bytes))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_opens_a_computer_for_ssh() {
    let stack = Stack::new().await;
    let a = Computer::first(&stack).await;
    let b = a.add(&stack, "b", false).await;

    let line = either(
        "echo \"$ZACK_HOME\"; echo no >&2; exit 7",
        "$env:ZACK_HOME; [Console]::Error.WriteLine('no'); exit 7",
    );
    let run = a.runs(&b, &line).await;
    assert_eq!(run.status.code(), Some(7), "{}", show(&run.stderr));
    assert_eq!(
        show(&run.stdout).trim(),
        b.cli.home.0.join("zack").to_str().unwrap()
    );
    assert_eq!(show(&run.stderr).trim(), "no");
    // The same without the settings of `ssh`, for agents. A word stays a word on every system.
    let words = ["on", "b", "--", "git", "-c", "x.y=a  'b'", "config", "x.y"];
    let run = a.cli.run(&words, "").await;
    assert_eq!(
        (show(&run.stdout).trim(), run.status.code()),
        ("a  'b'", Some(0)),
        "{}",
        show(&run.stderr)
    );

    // 50 MB there and back.
    let much: Vec<u8> = (0..50 * 1024 * 1024 / 32)
        .flat_map(|_| keys::random::<32>())
        .collect();
    let (here, back) = (a.cli.home.0.join("much"), a.cli.home.0.join("back"));
    let there = b.cli.home.0.join("there");
    fs::write(&here, &much).unwrap();
    let began = Instant::now();
    let to = format!("of={}", there.display());
    let mut up = a
        .cli
        .command(&["on", "b", "--", "dd", "bs=65536", &to])
        .await;
    let up = up.stdin(fs::File::open(&here).unwrap()).output();
    let up = up.await.unwrap();
    assert!(up.status.success(), "{}", show(&up.stderr));
    assert_eq!(sum(&fs::read(&there).unwrap()), sum(&much));
    let half = began.elapsed();
    let from = there.to_str().unwrap();
    let mut down = a.cli.command(&["on", "b", "--", "cat", from]).await;
    let down = down.stdout(fs::File::create(&back).unwrap()).status();
    assert!(down.await.unwrap().success());
    assert_eq!(sum(&fs::read(&back).unwrap()), sum(&much));
    println!(
        "50 MB there in {half:?}, and back in {:?}",
        began.elapsed() - half
    );

    // `scp`, where the program for it is installed.
    let places = ["/usr/lib/openssh/sftp-server", "/usr/libexec/sftp-server"];
    if places.iter().any(|at| Path::new(at).exists()) {
        let config = a.cli.home.0.join(".ssh/config");
        let copy = Command::new("scp")
            .env_clear()
            .envs(
                a.cli
                    .command(&[])
                    .await
                    .as_std()
                    .get_envs()
                    .filter_map(|(k, v)| Some((k, v?))),
            )
            .arg("-F")
            .arg(config)
            .args(["-o", "BatchMode=yes"])
            .arg(format!("b.zack:{}", there.display()))
            .arg(a.cli.home.0.join("copied"))
            .output()
            .await
            .unwrap();
        assert!(copy.status.success(), "{}", show(&copy.stderr));
        assert!(fs::read(a.cli.home.0.join("copied")).unwrap() == much);
    }

    // A port of that computer, and none of the network around it.
    let page = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = page.local_addr().unwrap().port();
    let served = std::thread::spawn(move || {
        page.accept().unwrap().0.write_all(b"page").unwrap();
    });
    let way = format!("127.0.0.1:{port}");
    let page = a.ssh(&["-W", &way], &b, "").await.output().await.unwrap();
    assert_eq!(show(&page.stdout), "page", "{}", show(&page.stderr));
    served.join().unwrap();
    // A Mac has only one address of its own.
    if let Ok(other) = std::net::TcpListener::bind("127.0.0.2:0") {
        other.set_nonblocking(true).unwrap();
        let way = other.local_addr().unwrap().to_string();
        let no = a.ssh(&["-W", &way], &b, "").await.output().await.unwrap();
        assert!(!no.status.success(), "{}", show(&no.stderr));
        assert!(other.accept().is_err(), "it got around that computer");
    }

    // One way: the new one does not come to the first, until somebody there lets it.
    b.refused(&a, "does not let b in").await;
    let no = a.cli.run(&["computer", "allow", "b"], "").await;
    assert!(
        show(&no.stderr).contains("Only a person"),
        "an agent opened a computer"
    );
    let (mut allow, said) = a.terminal(&["computer", "allow", "b"]).await;
    assert!(allow.success().await, "{}", held(&said));
    seen(&said, "the yes", |said| {
        said.contains("may come to this computer").then_some(())
    })
    .await;
    b.refused(&a, "zack computer agents on").await;
    a.person(&["computer", "agents", "on"]).await;
    assert_eq!(show(&b.runs(&a, "echo in").await.stdout).trim(), "in");

    // The list, the page and the diary say the same.
    let list = a.says(&["computer", "list"]).await;
    let row = list.lines().find(|row| row.starts_with("b "));
    assert!(
        // After that it may say that it runs as administrator.
        row.is_some_and(|row| row.contains(&format!(
            " on, {}, agents may work there",
            zack_cli::road::system()
        ))),
        "{list}"
    );
    let page = stack.get("/access").await.is(200).body;
    assert!(
        page.contains("</i>b</b>") && page.contains("zack computer add"),
        "{page}"
    );
    let diary = b.says(&["computer", "log"]).await;
    assert!(
        diary.contains(&format!("{}  an agent came here", a.name())),
        "{diary}"
    );
    assert!(!diary.contains("65536"), "nobody notes what was typed");
    // The key of a line and the key of a computer never reach the server.
    assert_eq!(
        stack.stored(text(&b.own()["secret"])).await,
        Vec::<String>::new()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_gets_in_without_a_signature_or_with_an_old_line() {
    let stack = Stack::new().await;
    let a = Computer::first(&stack).await;
    let mut line = a.line("b").await;

    // The page of the line gives out the installer that knows its code, and never the key.
    let script = stack
        .send(stack.http.get(format!("{}/{}", stack.origin, line.code)))
        .await
        .is(200);
    assert!(
        script.body.contains(&format!("CODE='{}'", line.code)) && !script.body.contains(&line.key)
    );
    let windows = stack.http.get(format!("{}/{}", stack.origin, line.code));
    let windows = stack
        .send(windows.header("user-agent", "WindowsPowerShell/5.1"))
        .await
        .is(200);
    assert!(windows.body.contains(&format!("$Code = '{}'", line.code)));

    // Whoever has the code and not the key gets no further, and the code is gone with that.
    let wrong = format!("{} {}", line.code, "a".repeat(line.key.len()));
    let (_home, mut joining, log) = join(&stack, &wrong).await;
    assert!(!joining.success().await);
    seen(&log, "the next step", |log| {
        log.contains("not one of yours yet").then_some(())
    })
    .await;
    let (_home, mut joining, log) = join(&stack, &line.both()).await;
    assert!(!joining.success().await);
    seen(&log, "a used line", |log| {
        log.contains("used already").then_some(())
    })
    .await;
    let script = stack
        .send(stack.http.get(format!("{}/{}", stack.origin, line.code)))
        .await
        .is(200);
    assert!(script.body.contains("exit 1") && !script.body.contains("CODE="));
    line.adding.child.kill().unwrap();

    // One that is too old.
    let mut line = a.line("b").await;
    sqlx::query("UPDATE auth_challenges SET created_at=now()-interval '1 hour',expires_at=now()-interval '1 second' WHERE workspace_id=$1 AND kind='computer'")
        .bind(stack.ws)
        .execute(&stack.pool)
        .await
        .unwrap();
    let (_home, mut joining, log) = join(&stack, &line.both()).await;
    assert!(!joining.success().await);
    seen(&log, "an old line", |log| {
        log.contains("too old").then_some(())
    })
    .await;
    line.adding.child.kill().unwrap();

    // A person who sees another number says no.
    let mut line = a.line("b").await;
    let (_home, mut joining, log) = join(&stack, &line.both()).await;
    line.number().await;
    line.adding.press("n\r");
    assert!(!joining.success().await);
    seen(&log, "the no", |log| log.contains("said no").then_some(())).await;
    assert!(!line.adding.success().await);
    // The same at the new one, also when the first one said yes already.
    let mut line = a.line("b").await;
    let (_home, mut joining, log) = join(&stack, &line.both()).await;
    line.number().await;
    line.adding.press("\r");
    line.shows("Now press Enter on b too.").await;
    // What is typed before the question answers nothing.
    seen(&log, "the question", number).await;
    joining.press("n\r");
    assert!(!joining.success().await);
    line.shows("The person at the new computer said no.").await;
    assert!(!line.adding.success().await);
    // Nothing of these is signed in, and none is in the list.
    let left = "SELECT count(*) FROM connections WHERE workspace_id=$1 AND revoked_at IS NULL AND scopes<>'{}' AND device_label='Test-Host'";
    assert_eq!(stack.count(left).await, 0);
    let named = "SELECT count(*) FROM machines WHERE workspace_id=$1 AND name IS NOT NULL";
    assert_eq!(stack.count(named).await, 1);

    // A server that was broken into writes a computer of its own into the table, in the name of `a`.
    let b = a.add(&stack, "b", false).await;
    let other = stack.cli("other").await;
    let secret = trust::new_secret();
    let (key, by) = (trust::public(&secret), trust::public(&a.key()));
    let person: Id = text(&a.own()["person"]).parse().unwrap();
    let word = Belongs {
        person,
        key: &key,
        name: "evil",
        system: "Linux",
        reaches: true,
        at: Utc::now().timestamp_millis(),
        by: &by,
    };
    // The best it can do: its own signature, with the name of `a` below it.
    let forged = secret.sign(&word.text()).to_bytes();
    sqlx::query(
        "INSERT INTO machines(workspace_id,person_id,connection_id,key,system,root,name,signed_by,signed_ms,signature,reaches)
         VALUES($1,$2,$3,$4,'Linux',false,'evil',$5,$6,$7,true)",
    )
    .bind(stack.ws)
    .bind(person)
    .bind(text(&other.profile["connection_id"]).parse::<Id>().unwrap())
    .bind(&key.0[..])
    .bind(&by.0[..])
    .bind(word.at)
    .bind(&forged[..])
    .execute(&stack.pool)
    .await
    .unwrap();
    // The server lets it to the relay, and still both computers send it away.
    for to in [&a, &b] {
        let there = trust::public(&to.key());
        assert_eq!(
            knock(&stack, secret.to_bytes(), &there).await,
            json!({"no":"unknown"})
        );
        assert!(to.own()["known"].get(key.to_string()).is_none());
    }
    // The key of `a` itself would do, so this knocks right.
    let there = trust::public(&b.key());
    let own = a.key().to_bytes();
    drop(a);
    assert_eq!(knock(&stack, own, &there).await, json!({"got":0}));
}
/// Asks for a visit and returns the answer.
async fn knock(stack: &Stack, secret: [u8; 32], to: &Key) -> Value {
    let relay = format!("{}/road/", stack.origin);
    let endpoint = net::endpoint(secret, &relay, &[], net::system())
        .await
        .unwrap();
    let connection = endpoint.connect(net::at(to, &relay).unwrap(), net::ROAD);
    let connection = tokio::time::timeout(Duration::from_secs(20), connection)
        .await
        .unwrap()
        .unwrap();
    let (mut write, read) = connection.open_bi().await.unwrap();
    let hello = json!({"visit":"ab".repeat(32),"got":0,"again":false});
    write
        .write_all(format!("{hello}\n").as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    BufReader::new(read).read_line(&mut answer).await.unwrap();
    serde_json::from_str(&answer).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_computer_is_out_at_once() {
    let stack = Stack::new().await;
    let a = Computer::first(&stack).await;
    let b = a.add(&stack, "b", true).await;
    let c = b.add(&stack, "c", false).await;
    // A signature of one that may go to the others counts at all of them.
    assert_eq!(show(&a.runs(&c, "echo in").await.stdout).trim(), "in");

    let pid = c.cli.home.0.join("pid");
    let at = pid.display();
    let line = either(
        &format!("echo $$ >{at}; "),
        &format!("[IO.File]::WriteAllText('{at}', \"$PID\"); "),
    );
    let mut open = b.ssh(&[], &c, &(line + &echoes())).await;
    let mut open = open.stdin(Stdio::piped()).spawn().unwrap();
    let (mut input, mut output) = (open.stdin.take().unwrap(), open.stdout.take().unwrap());
    echo(&mut input, &mut output, "one\n").await;
    let list = c.says(&["computer", "list"]).await;
    // Without a terminal it counts as an agent.
    assert!(
        list.contains("An agent from b works on this computer now"),
        "{list}"
    );

    // On the phone.
    let page = stack.get("/access").await.is(200);
    let id: Id = sqlx::query_scalar("SELECT id FROM machines WHERE workspace_id=$1 AND name='b'")
        .bind(stack.ws)
        .fetch_one(&stack.pool)
        .await
        .unwrap();
    let (csrf, id) = (page.hidden("csrf"), id.to_string());
    let remove = format!("remove:machine:{id}:");
    let press = [("csrf", &*csrf), ("action", &remove)];
    let before = b.own();
    let began = Instant::now();
    stack.submit("/access", &press).await.is(303);
    let ended = tokio::time::timeout(Duration::from_secs(5), open.wait()).await;
    assert!(
        !ended
            .unwrap_or_else(|_| {
                let logs = [&a, &b, &c].map(|it| held(&it.log).clone());
                panic!("the shell still runs after 5 s: {logs:#?}")
            })
            .unwrap()
            .success()
    );
    println!("the shell ended {:?} after the removal", began.elapsed());
    let pid = fs::read_to_string(&pid).unwrap();
    let gone = || {
        let look = match cfg!(windows) {
            true => std::process::Command::new("tasklist")
                .args(["/NH", "/FI", &format!("PID eq {}", pid.trim())])
                .output(),
            false => std::process::Command::new("ps")
                .args(["-o", "pid=", "-p", pid.trim()])
                .output(),
        };
        !show(&look.unwrap().stdout).contains(pid.trim())
    };
    while !gone() {
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "what it started still runs"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let again = b.runs(&c, "echo in").await;
    assert!(!again.status.success() && again.stdout.is_empty());

    // The others still trust what it added before, and nobody needs a new line.
    assert_eq!(show(&a.runs(&c, "echo in").await.stdout).trim(), "in");
    let key = trust::public(&b.key());
    assert!(c.own()["removed"].as_array().unwrap().contains(&json!(key)));
    // An old backup of the server brings it back into the list, and no computer lets it in.
    let connection = "UPDATE connections SET revoked_at=NULL,archived_at=NULL WHERE workspace_id=$1 AND id=(SELECT connection_id FROM machines WHERE workspace_id=$1 AND key=$2)";
    let family = "UPDATE token_families SET revoked_at=NULL WHERE workspace_id=$1 AND connection_id=(SELECT connection_id FROM machines WHERE workspace_id=$1 AND key=$2)";
    let machine = "UPDATE machines SET removed_at=NULL,asked_at=NULL,looked_at=NULL WHERE workspace_id=$1 AND key=$2";
    for sql in [connection, family, machine] {
        sqlx::query(sql)
            .bind(stack.ws)
            .bind(&key.0[..])
            .execute(&stack.pool)
            .await
            .unwrap();
    }
    let secret = zack_proto::road::unhex(text(&before["secret"])).unwrap();
    assert_eq!(
        knock(&stack, secret, &trust::public(&c.key())).await,
        json!({"no":"unknown"})
    );

    // Closed, on the computer itself. The server cannot open it, and neither can an agent.
    c.says(&["computer", "close"]).await;
    a.refused(&c, "c is closed").await;
    let sql = "UPDATE machines SET closed=false WHERE workspace_id=$1";
    sqlx::query(sql)
        .bind(stack.ws)
        .execute(&stack.pool)
        .await
        .unwrap();
    a.refused(&c, "c is closed").await;
    let no = c.cli.run(&["computer", "open"], "").await;
    assert!(show(&no.stderr).contains("Only a person"));

    // Nobody promises anything for one that is off. The list and the answer say the same.
    let mut c = c;
    c.listener.kill().await.unwrap();
    let said = a.says(&["computer", "remove", "c"]).await;
    assert!(
        said.contains("Until then zack computer list shows it"),
        "{said}"
    );
    let list = a.says(&["computer", "list"]).await;
    assert!(
        list.contains("removed, but it has not looked since"),
        "{list}"
    );
}

/// Not a test of its own: the program that the next one starts as an agent.
#[cfg(unix)]
#[test]
fn says_it_and_is_gone() {
    if let Some(socket) = std::env::var_os("ZACK_TEST_SOCKET") {
        let mut line = std::os::unix::net::UnixStream::connect(socket).unwrap();
        let order = json!({"type":"computers","do":{"agents":true}});
        line.write_all(format!("{order}\n").as_bytes()).unwrap();
        std::process::exit(7);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agents_work_on_a_computer_only_after_a_person_there_allowed_it() {
    let stack = Stack::new().await;
    let a = Computer::first(&stack).await;
    let b = a.add_for(&stack, "b", false, false).await;

    // An agent has no terminal.
    let echo = ["on", "b", "--", "git", "--version"];
    let run = a.cli.run(&echo, "").await;
    assert!(!run.status.success() && run.stdout.is_empty());
    let said = show(&run.stderr);
    assert!(
        said.contains("in a terminal on b: zack computer agents on"),
        "{said}"
    );
    b_refuses(&a, &b).await;
    // A person has one, and it does not help an agent that runs in one.
    assert!(a.person(&echo).await.contains("git version"));
    let mut inside = a.cli.command(&echo).await;
    let (mut inside, said) = Terminal::start(inside.env("CLAUDECODE", "1"));
    assert!(!inside.success().await);
    assert!(!held(&said).contains("git version"));

    // It cannot allow itself in either, also not without `zack`.
    let no = b.cli.run(&["computer", "agents", "on"], "").await;
    assert!(show(&no.stderr).contains("Only a person"));
    #[cfg(unix)]
    {
        let id = b.cli.field("profile_id");
        let socket = b.cli.home.0.join(format!("zack/daemon-{id}.sock"));
        for order in [
            json!({"type":"computers","do":{"agents":true}}),
            json!({"type":"computers","do":{"close":false}}),
            json!({"type":"computers","do":{"allow":"a"}}),
            json!({"type":"computer_add"}),
            json!({"type":"computer_answer","yes":true,"both":true}),
        ] {
            let mut order = order;
            if fs::File::open("/dev/tty").is_ok() {
                // Somebody runs this test in a terminal. The variable of an agent is not theirs.
                order = json!({"type":"nothing"});
            }
            let reply = zack_cli::daemon::ask(&socket, &order).await;
            let reply = reply.map_or_else(|e| e.to_string(), |reply| reply.to_string());
            assert!(
                reply.contains("Only a person") || order["type"] == "nothing",
                "{reply}"
            );
        }
        // One that does not wait for the answer cannot be looked at any more.
        for _ in 0..10 {
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "computers::says_it_and_is_gone"])
                .env("ZACK_TEST_SOCKET", &socket)
                .env("CLAUDECODE", "1")
                .stdout(Stdio::null())
                .status();
            assert_eq!(status.await.unwrap().code(), Some(7));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(b.own()["agents_allowed"] == false);
    }
    b_refuses(&a, &b).await;

    b.person(&["computer", "agents", "on"]).await;
    assert_eq!(show(&a.runs(&b, "echo in").await.stdout).trim(), "in");
    let mut open = a.ssh(&[], &b, &echoes()).await;
    let mut open = open.stdin(Stdio::piped()).spawn().unwrap();
    let (mut input, mut output) = (open.stdin.take().unwrap(), open.stdout.take().unwrap());
    self::echo(&mut input, &mut output, "one\n").await;
    // On the phone it can only be taken away, and whoever is there has to go. Shared folders end too.
    let ends = b.ends();
    let words = "Close a computer or end its agents, and its shared folders end too.";
    let old = stack.get("/computers").await.is(303);
    assert_eq!(old.location, "/access");
    let page = stack.get("/access").await.is(200);
    assert_eq!(page.body.matches("Your agents<small>").count(), 1);
    assert!(page.body.contains(words), "{}", page.body);
    let id: Id = sqlx::query_scalar("SELECT id FROM machines WHERE workspace_id=$1 AND name='b'")
        .bind(stack.ws)
        .fetch_one(&stack.pool)
        .await
        .unwrap();
    let way = zack_proto::access::Thing::agents_way(id);
    let (csrf, end) = (page.hidden("csrf"), format!("end:machine:{id}:{way}"));
    assert!(page.body.contains(&format!("value=\"{end}\"")));
    let press = [("csrf", &*csrf), ("action", &*end)];
    stack.submit("/access", &press).await.is(303);
    let ended = tokio::time::timeout(Duration::from_secs(20), open.wait()).await;
    assert!(!ended.expect("it ends").unwrap().success());
    b_refuses(&a, &b).await;
    assert!(b.own()["agents_allowed"] == false && b.own()["shares_end"] == false);
    assert!(b.ends() > ends);
    let ends = b.ends();
    let said = b.says(&["computer", "agents", "off"]).await;
    assert!(
        said.contains("Shared folders of this computer end too."),
        "{said}"
    );
    assert!(b.ends() > ends);
    let page = stack.get("/access").await.is(200);
    assert!(!page.body.contains("Your agents<small>"), "{}", page.body);
    assert!(
        b.says(&["computer", "log"])
            .await
            .contains("an agent came here")
    );

    // A sign-in that may only read changes nothing.
    sqlx::query("UPDATE connections SET scopes='{read}' WHERE workspace_id=$1 AND id=$2")
        .bind(stack.ws)
        .bind(text(&a.cli.profile["connection_id"]).parse::<Id>().unwrap())
        .execute(&stack.pool)
        .await
        .unwrap();
    assert!(a.says(&["computer", "list"]).await.contains("b "));
    for what in ["close", "remove"] {
        let run = a.cli.run(&["computer", what, "b"], "").await;
        assert!(!run.status.success(), "{what}");
    }
    let touched = "SELECT count(*) FROM machines WHERE workspace_id=$1 AND (removed_at IS NOT NULL OR asked_at IS NOT NULL)";
    assert_eq!(stack.count(touched).await, 0);
}
async fn b_refuses(a: &Computer, b: &Computer) {
    a.refused(b, "b lets no agents in").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shell_outlasts_a_restart_of_the_server() {
    let mut stack = Stack::new().await;
    let a = Computer::first(&stack).await;
    let b = a.add(&stack, "b", false).await;
    let mut open = a
        .ssh(&[], &b, &echoes())
        .await
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut input, mut output) = (open.stdin.take().unwrap(), open.stdout.take().unwrap());
    echo(&mut input, &mut output, "one\n").await;
    stack.restart().await;
    let began = Instant::now();
    echo(&mut input, &mut output, "two\n").await;
    println!("the shell went on {:?} after the restart", began.elapsed());
    drop(input);
    let ended = tokio::time::timeout(Duration::from_secs(20), open.wait()).await;
    assert!(ended.expect("the end").unwrap().success());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_else_is_ever_asked() {
    let stack = Stack::new().await;
    let a = Computer::first(&stack).await;
    let b = a.add(&stack, "b", false).await;
    assert!(a.runs(&b, "true").await.status.success());

    // The code of the listener, with a list of the names it looks up. It has all it needs for a visit
    // and stays a while, as the network of iroh also asks for things in the background.
    let asked = Arc::new(Mutex::new(BTreeSet::new()));
    let names: net::Lookup = {
        let asked = asked.clone();
        Arc::new(move |host| {
            held(&asked).insert(host);
            Box::pin(async { Ok(vec![IpAddr::from([127, 0, 0, 1])]) })
        })
    };
    let relay = format!("{}/road/", stack.origin.replace("127.0.0.1", "localhost"));
    let endpoint = net::endpoint(trust::new_secret().to_bytes(), &relay, &[], names)
        .await
        .unwrap();
    let there = net::at(&trust::public(&b.key()), &relay).unwrap();
    // This one is in no list, so the relay does not let it in. It keeps trying.
    let visit =
        tokio::time::timeout(Duration::from_secs(8), endpoint.connect(there, net::ROAD)).await;
    assert!(!visit.is_ok_and(|visit| visit.is_ok()));
    let asked = held(&asked).clone();
    assert_eq!(asked, BTreeSet::from(["localhost".to_owned()]));

    #[cfg(target_os = "linux")]
    no_other_way(&stack, [&a, &b]);
    // Nobody went through the proxy that all of them were told about.
    let knocked = stack.proxy.accept().map(|_| ()).unwrap_err();
    assert_eq!(knocked.kind(), std::io::ErrorKind::WouldBlock);
}
#[cfg(target_os = "linux")]
fn no_other_way(stack: &Stack, computers: [&Computer; 2]) {
    // The listeners themselves: no UDP at all, and no TCP but to the server.
    let port = stack
        .origin
        .rsplit(':')
        .next()
        .unwrap()
        .parse::<u16>()
        .unwrap();
    for computer in computers {
        let pid = computer.listener.id().unwrap();
        let links = fs::read_dir(format!("/proc/{pid}/fd")).unwrap().flatten();
        let links = links.filter_map(|link| fs::read_link(link.path()).ok());
        let own: HashSet<String> = links
            .filter_map(|to| {
                Some(
                    to.to_str()?
                        .strip_prefix("socket:[")?
                        .strip_suffix(']')?
                        .to_owned(),
                )
            })
            .collect();
        for (table, tcp) in [
            ("udp", false),
            ("udp6", false),
            ("tcp", true),
            ("tcp6", true),
        ] {
            let rows = fs::read_to_string(format!("/proc/{pid}/net/{table}")).unwrap();
            for row in rows.lines().skip(1) {
                let row: Vec<&str> = row.split_whitespace().collect();
                if own.contains(row[9]) {
                    assert!(
                        tcp && row[2].ends_with(&format!(":{port:04X}")),
                        "{table}: {row:?}"
                    );
                }
            }
        }
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ssh_that_ends_early_ends_the_add() {
    let stack = Stack::new().await;
    let a = Computer::first(&stack).await;
    // It writes down what it was asked, reads what it gets, and fails.
    let (bin, asked) = (a.cli.home.0.join("bin"), a.cli.home.0.join("asked"));
    fs::create_dir(&bin).unwrap();
    let text = format!(
        "#!/bin/sh\necho \"$@\" >>{}\ncat >/dev/null\nexit 255\n",
        asked.display()
    );
    fs::write(bin.join("ssh"), text).unwrap();
    chmod(bin.join("ssh"), 0o755);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let zack = async |args: &[&str]| {
        let mut command = a.cli.command(args).await;
        command.env("PATH", &path);
        command
    };
    let on = ["on", "b", "--", "hostname"];
    let unknown = [&["--profile", "nonexistent"], &on[..]].concat();
    let no = zack(&unknown).await.output().await.unwrap();
    assert!(!no.status.success() && !asked.exists());
    let id = a.cli.field("profile_id");
    let known = [&["--profile", id], &on[..]].concat();
    let ended = zack(&known).await.output().await.unwrap();
    assert_eq!(ended.status.code(), Some(255), "{}", show(&ended.stderr));
    let said = fs::read_to_string(&asked).unwrap();
    assert!(said.contains(&format!("--profile {id} road to")), "{said}");

    let (mut adding, screen) = Terminal::start(&zack(&["computer", "add", "host"]).await);
    let began = Instant::now();
    assert!(!adding.success().await);
    assert!(began.elapsed() < Duration::from_secs(5));
    seen(&screen, "what to do", |screen| {
        screen
            .contains("Then run this again for a new line")
            .then_some(())
    })
    .await;
}

// The whole way of an update needs a program that may be changed. A Mac refuses one without its seal.
/// Ends what runs from this folder, also the listeners that nobody started here.
#[cfg(target_os = "linux")]
struct Ends(PathBuf);
#[cfg(target_os = "linux")]
impl Drop for Ends {
    fn drop(&mut self) {
        for entry in fs::read_dir("/proc").unwrap().flatten() {
            if fs::read_link(entry.path().join("exe")).is_ok_and(|exe| exe.starts_with(&self.0)) {
                let _ = std::process::Command::new("kill")
                    .arg(entry.file_name())
                    .status();
            }
        }
    }
}
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_that_loses_the_server_goes_back() {
    let stack = Stack::new().await;
    let a = Computer::first(&stack).await;
    let mut b = a.add(&stack, "b", false).await;
    let home = b.cli.home.0.clone();
    let (bin, next) = (home.join("bin"), home.join("next"));
    let _ends = Ends(bin.clone());
    fs::create_dir(&bin).unwrap();
    // What the server gives out here: it puts `next` in its place, as the installer does.
    let install = format!(
        "\"$ZACK_BIN_DIR/zack\" setup install {} --bin \"$ZACK_BIN_DIR\" --apps {1}/apps --shell {1}/.profile",
        next.display(),
        home.display()
    );
    let (curl, fails) = (bin.join("curl"), home.join("fails"));
    fs::write(&fails, "").unwrap();
    let fail = format!("[ ! -e {} ] || exit 22", fails.display());
    fs::write(
        &curl,
        format!("#!/bin/sh\n{fail}\ncat <<'END'\n{install}\nEND\n"),
    )
    .unwrap();
    chmod(&curl, 0o755);
    let zack = async |program: &Path, args: &[&str]| {
        let shape = b.cli.command(args).await;
        let mut command = Command::new(program);
        command.args(args).env_clear();
        for (name, value) in shape.as_std().get_envs() {
            command.env(name, value.unwrap_or_default());
        }
        // No other `zack` of whoever runs the tests.
        let run = command.env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        let run = run.stdin(Stdio::null()).output().await.unwrap();
        assert!(run.status.success(), "{args:?}: {}", show(&run.stderr));
        show(&run.stdout)
    };
    let first = zack_binary().await;
    let (to, apps, shell) = (
        bin.to_str().unwrap(),
        home.join("apps"),
        home.join(".profile"),
    );
    let places = ["--bin", to, "--apps", apps.to_str().unwrap()];
    let mut args = vec!["setup", "install", first.to_str().unwrap()];
    args.extend(places);
    args.extend(["--shell", shell.to_str().unwrap()]);
    zack(first, &args).await;
    let program = bin.join("zack");
    let old = fs::read(&program).unwrap();

    let update = async |new: &[u8], said: &str| {
        fs::write(&next, new).unwrap();
        chmod(&next, 0o755);
        zack(&program, &["computer", "update"]).await;
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            let diary = zack(first, &["computer", "log"]).await;
            if diary.contains(said) {
                return;
            }
            assert!(Instant::now() < until, "{diary}");
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    update(&old, "the new version was not installed").await;
    fs::remove_file(&fails).unwrap();
    update(&old, "this was the newest version already").await;
    let good = [&old[..], b"\n"].concat();
    update(&good, "the new version runs").await;
    assert!(fs::read(&program).unwrap() == good);
    assert_eq!(show(&a.runs(&b, "echo in").await.stdout).trim(), "in");

    update(b"#!/bin/sh\nexit 1\n", "The old one runs again").await;
    assert!(fs::read(&program).unwrap() == good);
    assert_eq!(show(&a.runs(&b, "echo in").await.stdout).trim(), "in");
    // The first listener made room.
    assert!(b.listener.wait().await.is_ok());
}

// What sees the screen is a script there. The other two systems have the real one, see the workflow `CI`.
#[cfg(target_os = "linux")]
#[path = "screens.rs"]
mod screens;
