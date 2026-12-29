//! `zack agent`: an agent of the person's own, on this computer or with its hands on another one.
//!
//! The agent is Pi (https://github.com/earendil-works/pi, MIT), downloaded once and unchanged. It reads its name from
//! the `package.json` beside it, and that one is ours. Everything it keeps is in Zack's private folder, so a Pi that
//! the person installed stays as it is.
//!
//! With `--on` the agent still runs here, with its sign-in and its skills. Only what its tools do happens on the other
//! computer, through `zack_hands`. It starts without Zack's tools and without an earlier talk, and leaves none.
use crate::{
    client::Client,
    commands::print_line,
    dir::Dir,
    door::{Ours, own, take},
    error::{Context, Error, Result},
    keys, os,
    profile::Store,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zack_hands::{Client as Hands, Clock, Event, Failure, Level, Stopped, Why};
use zack_proto::Id;

/// Everything of the agent, in Zack's private folder.
pub const DIR: &str = "agent";
const VERSION: &str = "1.12.0";
/// From the release of this version. A new version is a new number and new digests.
const ARCHIVES: [(&str, &str, &str, &str); 6] = [
    (
        "linux",
        "x86_64",
        "pi-linux-x64.tar.gz",
        "993e539ef8b49a0b90e6ea2bf343521af1f340917e4bbeef66c30b71711a0966",
    ),
    (
        "linux",
        "aarch64",
        "pi-linux-arm64.tar.gz",
        "5c3c02ebf6df79153b7dba9642b57f42868e00bc6439f43c258b80bb6ac270b7",
    ),
    (
        "macos",
        "x86_64",
        "pi-darwin-x64.tar.gz",
        "9f80ba641a765dbc97279397f41b635e0a2888094fca70031c132852756e6bcb",
    ),
    (
        "macos",
        "aarch64",
        "pi-darwin-arm64.tar.gz",
        "fbf4a8baf545d3f020c75f69bc4a4222ccad5c30a526c17d54716d7c7069f208",
    ),
    (
        "windows",
        "x86_64",
        "pi-windows-x64.zip",
        "e5a6085dabaeb534bf3893efab2976c56513dc14b61434e8e70c62af624950ee",
    ),
    (
        "windows",
        "aarch64",
        "pi-windows-arm64.zip",
        "db7358c9f332f7e722cc9fc5a28c399e9943cecac97562cb0a96e956890a29c1",
    ),
];
const SCRIPT: &str = include_str!("../assets/agent/zack.js");
/// Of one message from the agent: a file it writes.
const MAX_MESSAGE: u32 = 256 * 1024 * 1024;

#[derive(clap::Args)]
pub struct Args {
    /// Work on this other computer. The agent and its sign-in stay here.
    #[arg(long, value_name = "COMPUTER")]
    on: Option<String>,
    /// How long it may work there, from 1 to 8 hours.
    #[arg(long, requires = "on", default_value = "1", value_parser = clap::value_parser!(u64).range(1..=8))]
    hours: u64,
    /// It may read there, but write and run nothing.
    #[arg(long, requires = "on")]
    look: bool,
    /// A command whose input and output reach `zack hands` over there. For tests, until Zack has a road of its own.
    #[arg(long, hide = true, requires = "on", num_args = 1.., allow_hyphen_values = true)]
    through: Vec<String>,
}

pub async fn run(store: Store, profile: Option<&str>, exe: &Path, args: Args) -> Result<u8> {
    let dir = store.home().private_child(DIR)?;
    let visits = dir.private_child("visits")?;
    forget_visits(&visits).await?;
    let Some(on) = args.on else {
        let pi = install(&store, &dir).await?;
        let client = match store.select(profile) {
            Ok(id) => Some(Client::open(store.clone(), &id)?),
            // It also works for somebody who has no Zack yet.
            Err(_) => None,
        };
        if let Some(client) = &client {
            ask_for_home(&dir, client).await?;
        }
        return at_home(&dir, &pi, client.as_ref(), exe).await;
    };
    let level = if args.look { Level::Look } else { Level::Work };
    let time = Duration::from_secs(args.hours * 3600);
    let (input, output) = reach(&on, level, time, &args.through)?;
    let pi = install(&store, &dir).await?;
    visit(&dir, &visits, &pi, &on, time, Hands::new(input, output)).await
}

/// The way to another computer: a stream to a session of `zack_hands` there. The only place that knows how.
type Stream = (Box<dyn Read + Send>, Box<dyn Write + Send>);
fn reach(on: &str, level: Level, time: Duration, through: &[String]) -> Result<Stream> {
    let Some((program, args)) = through.split_first() else {
        return Err(Error::invalid(format!(
            "Zack has no way to {on} yet. It comes with one of the next versions."
        )));
    };
    let mut child = std::process::Command::new(os::program(program))
        .args(args)
        .args([level.as_str(), &time.as_secs().to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .at(program)?;
    match (child.stdout.take(), child.stdin.take()) {
        (Some(output), Some(input)) => Ok((Box::new(output), Box::new(input))),
        _ => Err(Error::invalid("The command has no input and output.")),
    }
}

// --- the program ---

/// Where Pi is. Downloads it the first time.
async fn install(store: &Store, dir: &Dir) -> Result<PathBuf> {
    let place = dir.private_child(format!("pi-{VERSION}"))?;
    let program = place.path().join("pi").join(match cfg!(windows) {
        true => "pi.exe",
        false => "pi",
    });
    // Two that start at once would unpack over each other.
    let _lock = store.lock_clients().await?;
    // Our name goes in last, so what has it is complete.
    if named(&place).is_ok_and(|named| named) {
        return Ok(program);
    }
    let here = (std::env::consts::OS, std::env::consts::ARCH);
    let Some((_, _, archive, digest)) = ARCHIVES.iter().find(|a| (a.0, a.1) == here) else {
        return Err(Error::invalid(
            "There is no agent for this kind of computer.",
        ));
    };
    let url =
        format!("https://github.com/earendil-works/pi/releases/download/v{VERSION}/{archive}");
    unpack(&place, &url, digest, "the agent").await?;
    let pi = place.child("pi")?;
    let mut package = package(&pi)?;
    package["piConfig"] = json!({"name":"zack","configDir":".zack"});
    own::write(&pi, "package.json", package.to_string().as_bytes())?;
    Ok(program)
}
fn package(pi: &Dir) -> Result<Value> {
    let path = pi.path().join("package.json");
    let bytes = std::fs::read(&path).at(path.display())?;
    serde_json::from_slice(&bytes)
        .map_err(|_| Error::invalid(format!("{} is no JSON.", path.display())))
}
fn named(place: &Dir) -> Result<bool> {
    Ok(package(&place.child("pi")?)?["piConfig"]["name"] == "zack")
}
/// Gets an archive of somebody else's program and unpacks it here, if it is the one with this digest.
/// `what` it is, for its person.
pub(crate) async fn unpack(place: &Dir, url: &str, digest: &str, what: &str) -> Result<()> {
    let archive = url.rsplit('/').next().unwrap_or_default();
    let bytes = download(url, what).await?;
    if hex::encode(Sha256::digest(&bytes)) != digest {
        return Err(Error::invalid(format!(
            "The download of {what} is not the one that belongs to this Zack. Nothing was installed."
        )));
    }
    own::write(place, archive, &bytes)?;
    // Windows has `tar`, too, and it reads zip.
    let unpacked = tokio::process::Command::new(os::unpacker())
        .arg("-xf")
        .arg(place.path().join(archive))
        .arg("-C")
        .arg(place.path())
        .stdin(Stdio::null())
        .status()
        .await
        .at("tar")?;
    own::remove(place, archive).at(archive)?;
    match unpacked.success() {
        true => Ok(()),
        false => Err(Error::invalid(format!("{what} could not be unpacked."))),
    }
}
async fn download(url: &str, what: &str) -> Result<Vec<u8>> {
    let failed = |_| Error::Network(format!("Zack could not get {what} from github.com."));
    let client = reqwest::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(failed)?;
    let answer = client.get(url).send().await;
    let mut answer = answer
        .and_then(reqwest::Response::error_for_status)
        .map_err(failed)?;
    let size = answer.content_length().unwrap_or(0);
    eprintln!("Getting {what}, once ({} MB).", size / 1_000_000);
    let (mut bytes, mut shown) = (vec![], 0);
    while let Some(chunk) = answer.chunk().await.map_err(failed)? {
        bytes.extend_from_slice(&chunk);
        let percent = bytes.len() as u64 * 100 / size.max(1);
        if percent > shown && std::io::stderr().is_terminal() {
            shown = percent;
            eprint!("\r{shown} %");
        }
    }
    if shown > 0 {
        eprintln!();
    }
    Ok(bytes)
}

// --- on this computer ---

async fn at_home(dir: &Dir, pi: &Path, client: Option<&Client>, exe: &Path) -> Result<u8> {
    let mut command = agent(dir, pi, client.map(|client| (client, exe)))?;
    match client {
        Some(_) => command.args(["--tools", "read,bash,edit,write,mcp__zack__*"]),
        None => command.args(["--tools", "read,bash,edit,write"]),
    };
    // The person's own shell, but not what this process was given.
    keys::strip_credentials(&mut command);
    attend(command, async {}).await
}
/// The command that both ways have in common.
fn agent(dir: &Dir, pi: &Path, zack: Option<(&Client, &Path)>) -> Result<tokio::process::Command> {
    let home = dir.private_child("home")?;
    // Without Zack's tools nothing reads this file, and it may belong to an agent that starts at this moment.
    if let Some((client, exe)) = zack {
        let servers = json!({"mcpServers":{"zack":{"command":exe,"exposure":"direct",
            "args":["--profile",client.id(),"mcp"],"env":{"ZACK_HOME":client.store().root()}}}});
        own::write(&home, "mcp.json", servers.to_string().as_bytes())?;
    }
    own::write(&home, "zack.js", SCRIPT.as_bytes())?;
    // From here on it belongs to the person, `/settings` writes it.
    if home.entry("settings.json").is_err() {
        own::write(&home, "settings.json", br#"{"quietStartup":"header"}"#)?;
    }
    let mut command = tokio::process::Command::new(pi);
    command
        .arg("--agent-dir")
        .arg(home.path())
        // Pi asks its makers for news otherwise.
        .args(["--offline", "--no-approve", "--no-extensions"]);
    if zack.is_some() {
        command.args(["--extension", "builtin:mcp"]);
    }
    command.arg("--extension").arg(home.path().join("zack.js"));
    Ok(command)
}
/// Runs the agent in this terminal until it ends, beside something else that this ends then.
async fn attend(
    mut command: tokio::process::Command,
    beside: impl Future<Output = ()>,
) -> Result<u8> {
    let mut child = command.kill_on_drop(true).spawn().at("agent")?;
    let _tied = os::tie(&child);
    let mut stops = os::Stops::new(true)?;
    let mut beside = std::pin::pin!(beside);
    let mut busy = true;
    loop {
        let stop = tokio::select! {
            status = child.wait() => return Ok(os::exit_code(status.at("agent")?)),
            () = &mut beside, if busy => { busy = false; continue }
            stop = stops.next() => stop,
        };
        // Ctrl-C in a terminal already reaches the agent.
        if let (Some(pid), true) = (child.id(), stop != os::Stop::Interrupt) {
            os::pass_on(stop, pid).await;
        }
    }
}

/// Asks once which computer is always on: the one where an agent can go on while the others sleep.
async fn ask_for_home(dir: &Dir, client: &Client) -> Result<()> {
    if dir.entry("home.json").is_ok() || !std::io::stdin().is_terminal() {
        return Ok(());
    }
    let here = zack_proto::place::computer().unwrap_or_else(|| "this computer".into());
    // Without an answer of the server the question comes the next time.
    let Ok(all) = computers(client).await else {
        return Ok(());
    };
    let mut names = vec![here.clone()];
    names.extend(all.into_iter().filter(|name| *name != here));
    // With only one there is nothing to choose. The question comes with the second.
    if names.len() == 1 {
        return Ok(());
    }
    print_line("Which of your computers is always on? Zack asks this once.")?;
    for (n, name) in names.iter().enumerate() {
        let this = if n == 0 { " (this one)" } else { "" };
        print_line(&format!("  {}  {name}{this}", n + 1))?;
    }
    let chosen = loop {
        eprint!("Number, or Enter for this one: ");
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).at("terminal")? == 0 {
            return Ok(());
        }
        match line.trim().parse::<usize>() {
            _ if line.trim().is_empty() => break 0,
            Ok(n) if (1..=names.len()).contains(&n) => break n - 1,
            _ => {}
        }
    };
    let home = json!({"computer":names[chosen]});
    own::write(dir, "home.json", home.to_string().as_bytes())
}
/// The computers where an agent of this person is signed in. Where the person is themselves, that is a browser.
async fn computers(client: &Client) -> Result<BTreeSet<String>> {
    let me = client.profile().actor_id;
    let ask = |input: Value| async move { client.call_op("directory", &input, None).await };
    let mine = ask(json!({"actor":me})).await?;
    let owner = mine.data()["items"][0]["owner"].as_str();
    let person = owner.and_then(|id| id.parse().ok()).unwrap_or(me);
    let everybody = ask(json!({"limit":100})).await?;
    let is = |value: &Value| value.as_str().and_then(|id| id.parse::<Id>().ok()) == Some(person);
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    Ok(list(&everybody.data()["items"])
        .iter()
        .filter(|actor| is(&actor["owner"]))
        .flat_map(|actor| list(&actor["targets"]))
        .filter(|target| target["enabled"] == true)
        .filter_map(|target| Some(target["device_label"].as_str()?.to_owned()))
        .collect())
}

// --- on another computer ---

/// Takes away what a visit left that was killed.
async fn forget_visits(visits: &Dir) -> Result<()> {
    for name in visits.names()? {
        let place = visits.path().join(name);
        if os::connect(&os::line_in(&place)).await.is_err() {
            take(&place, Ours::Tree).at(place.display())?;
        }
    }
    Ok(())
}

/// What the agent on this side may ask, and what it hears.
struct Visit {
    on: String,
    hands: Hands,
    begun: Clock,
    time: Duration,
    /// Somebody ended it here, or its time is over here, whatever the other computer says.
    closed: AtomicBool,
}
impl Visit {
    fn late(&self) -> bool {
        self.begun.elapsed() >= self.time
    }
    /// Ends it on both sides and says what is known about the other one.
    fn end(&self) -> String {
        self.closed.store(true, Ordering::SeqCst);
        self.said(self.hands.end())
    }
    fn said(&self, stopped: Result<Stopped, Failure>) -> String {
        let on = &self.on;
        match stopped {
            Ok(Stopped { left: 0, why }) => {
                let time = match why == Why::Time || self.late() {
                    true => "The time is over. ",
                    false => "",
                };
                format!("{time}Everything that the agent started on {on} has stopped.")
            }
            Ok(Stopped { left, .. }) => {
                format!(
                    "{left} of the programs that the agent started on {on} did not stop. Look there."
                )
            }
            Err(_) => format!(
                "The contact to {on} is lost. Nobody can say from here whether everything has stopped. {on} ends it by itself within 30 seconds."
            ),
        }
    }
}

async fn visit(
    dir: &Dir,
    visits: &Dir,
    pi: &Path,
    on: &str,
    time: Duration,
    hands: Hands,
) -> Result<u8> {
    let begun = Clock::now();
    let hello = {
        let hands = hands.clone();
        blocking(move || hands.hello()).await?
    };
    let hello = hello.map_err(|e| Error::Network(format!("{on} does not answer. {e}")))?;
    let time = match hello["secondsLeft"].as_u64() {
        Some(left) => time.min(Duration::from_secs(left)),
        None => time,
    };
    // What the agent puts aside belongs to the other computer, so it goes at the end.
    let own = visits.private_child(&uuid::Uuid::new_v4().simple().to_string()[..12])?;
    let line = os::line_in(own.path());
    let mut listener = os::bind(&line)?;
    let look = hello["level"] == Level::Look.as_str();
    let ends = SystemTime::now() + time;
    let ends = ends
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let told = json!({"socket":line,"tmp":own.path(),"on":on,"ends":ends.as_millis() as u64,"level":hello["level"],
        "os":hello["os"],"home":hello["home"],"shell":hello["shell"]});
    let mut command = agent(dir, pi, None)?;
    command
        .args(["--no-session", "--no-context-files", "--tools"])
        .arg(if look {
            "read,ls"
        } else {
            "read,bash,edit,write"
        })
        .current_dir(own.path());
    keys::strip_credentials(&mut command);
    command.env("ZACK_AGENT_VISIT", told.to_string());
    for name in ["TMPDIR", "TMP", "TEMP"] {
        command.env(name, own.path());
    }
    let visit = Arc::new(Visit {
        on: on.into(),
        hands,
        begun,
        time,
        closed: AtomicBool::new(false),
    });
    let clock = async {
        while !visit.late() && !visit.hands.is_over() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let visit = visit.clone();
        let _ = blocking(move || visit.end()).await;
    };
    let serve = async {
        loop {
            match os::accept(&mut listener).await {
                Ok(line) if os::same_user(&line) => {
                    tokio::spawn(visit.clone().answer(line));
                }
                Ok(_) => {}
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    };
    let beside = async {
        tokio::join!(clock, serve);
    };
    let code = attend(command, beside).await;
    let message = {
        let visit = visit.clone();
        blocking(move || visit.end()).await?
    };
    drop(listener);
    os::unbind(&line);
    take(own.path(), Ours::Tree).at(own.path().display())?;
    print_line(&message)?;
    code
}
async fn blocking<T: Send + 'static>(act: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    let done = tokio::task::spawn_blocking(act).await;
    done.map_err(|_| Error::invalid("internal task"))
}

/// Messages between the agent and this process: a length, a letter and bytes. The agent sends `q`, a question in JSON,
/// and `d`, the content that goes with it. It gets any number of `o`, output, and then `r`, the result, or `e`, an error.
async fn hear(line: &mut (impl AsyncReadExt + Unpin), letter: u8) -> Option<Vec<u8>> {
    let length = line.read_u32().await.ok()?;
    if !(1..=MAX_MESSAGE).contains(&length) || line.read_u8().await.ok()? != letter {
        return None;
    }
    let mut bytes = vec![0; length as usize - 1];
    line.read_exact(&mut bytes).await.ok()?;
    Some(bytes)
}
impl Visit {
    async fn answer(self: Arc<Self>, line: os::Line) {
        let (mut read, mut write) = line.into_split();
        let (Some(question), Some(content)) =
            (hear(&mut read, b'q').await, hear(&mut read, b'd').await)
        else {
            return;
        };
        let Ok(question) = serde_json::from_slice::<Value>(&question) else {
            return;
        };
        let (to, mut replies) = tokio::sync::mpsc::channel::<(u8, Vec<u8>)>(16);
        let gone = Arc::new(AtomicBool::new(false));
        let work = {
            let (visit, gone) = (self, gone.clone());
            tokio::task::spawn_blocking(move || {
                let say = |letter, bytes| to.blocking_send((letter, bytes)).is_ok();
                let (letter, last) =
                    match visit.act(question, content, &gone, &|bytes| say(b'o', bytes)) {
                        Ok(result) => (b'r', result),
                        Err(failure) => (b'e', failure.to_json()),
                    };
                say(letter, last.to_string().into_bytes());
            })
        };
        let writing = async {
            while let Some((letter, bytes)) = replies.recv().await {
                write.write_u32(bytes.len() as u32 + 1).await?;
                write.write_u8(letter).await?;
                write.write_all(&bytes).await?;
            }
            write.flush().await
        };
        tokio::select! {
            _ = writing => {}
            // The agent says nothing more, so this ends when it hangs up.
            _ = read.read_u8() => {}
        }
        gone.store(true, Ordering::SeqCst);
        drop(replies);
        let _ = work.await;
    }
    fn act(
        &self,
        question: Value,
        content: Vec<u8>,
        gone: &AtomicBool,
        output: &dyn Fn(Vec<u8>) -> bool,
    ) -> Result<Value, Failure> {
        let path = || question["path"].as_str().unwrap_or_default();
        let hands = &self.hands;
        if question["op"] == "over" {
            while !hands.is_over() && !gone.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
            }
            return Ok(json!({"message":self.said(hands.wait())}));
        }
        if self.closed.load(Ordering::SeqCst) || self.late() {
            return Err(Failure::new("ended", "the time is over"));
        }
        match question["op"].as_str() {
            Some("read") => {
                output(hands.read(path())?);
                Ok(json!({}))
            }
            Some("write") => hands.write(path(), &content).map(|()| json!({})),
            Some("entries") => hands
                .entries(path())
                .map(|entries| json!({"entries":entries})),
            _ => {
                let call = hands.start(question, content)?;
                loop {
                    match call.next_within(Duration::from_millis(200)) {
                        // Whoever drops a call stops it over there.
                        None if gone.load(Ordering::SeqCst) => {
                            return Err(Failure::new("aborted", "aborted"));
                        }
                        None => {}
                        Some(Ok(Event::Event(frame))) => {
                            if !output(frame.payload) {
                                return Err(Failure::new("aborted", "aborted"));
                            }
                        }
                        Some(Ok(Event::Done(frame))) => {
                            if !frame.payload.is_empty() {
                                output(frame.payload);
                            }
                            return Ok(frame.json);
                        }
                        Some(Err(failure)) => return Err(failure),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_an_agent_for_every_system_zack_runs_on() {
        let here = (std::env::consts::OS, std::env::consts::ARCH);
        assert!(ARCHIVES.iter().any(|a| (a.0, a.1) == here));
        for (os, _, archive, digest) in ARCHIVES {
            assert_eq!(digest.len(), 64);
            assert_eq!(archive.ends_with(".zip"), os == "windows");
        }
    }

    /// Asks like `zack.js` does. The letter and the content of everything that comes back.
    async fn ask(at: &Path, question: Value, content: &[u8]) -> Vec<(u8, String)> {
        let mut line = os::connect(at).await.unwrap();
        for (letter, bytes) in [(b'q', question.to_string().as_bytes()), (b'd', content)] {
            line.write_u32(bytes.len() as u32 + 1).await.unwrap();
            line.write_u8(letter).await.unwrap();
            line.write_all(bytes).await.unwrap();
        }
        let mut heard = vec![];
        while let Ok(length) = line.read_u32().await {
            let letter = line.read_u8().await.unwrap();
            let mut bytes = vec![0; length as usize - 1];
            line.read_exact(&mut bytes).await.unwrap();
            heard.push((letter, String::from_utf8(bytes).unwrap()));
            if letter != b'o' {
                break;
            }
        }
        heard
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_the_agent_asks_happens_over_there_until_the_end() {
        let folder = format!("zack-agent-test-{}", uuid::Uuid::new_v4().simple());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir(&folder).unwrap();
        let (far_input, near_output) = std::io::pipe().unwrap();
        let (near_input, far_output) = std::io::pipe().unwrap();
        let session = zack_hands::Session::new(Level::Work, None);
        std::thread::spawn(move || session.serve(far_input, far_output));
        let visit = Arc::new(Visit {
            on: "far".into(),
            hands: Hands::new(near_input, near_output),
            begun: Clock::now(),
            time: Duration::from_secs(60),
            closed: AtomicBool::new(false),
        });
        let at = os::line_in(&folder);
        let mut listener = os::bind(&at).unwrap();
        let host = visit.clone();
        let serving = tokio::spawn(async move {
            while let Ok(line) = os::accept(&mut listener).await {
                tokio::spawn(host.clone().answer(line));
            }
        });

        let file = folder.join("deep").join("file");
        let write = json!({"op":"write","path":file});
        assert_eq!(ask(&at, write, b"words").await, [(b'r', "{}".into())]);
        assert_eq!(std::fs::read(&file).unwrap(), b"words");
        let read = ask(&at, json!({"op":"read","path":file}), b"").await;
        assert_eq!(read, [(b'o', "words".into()), (b'r', "{}".into())]);
        let list = ask(&at, json!({"op":"entries","path":folder.join("deep")}), b"").await;
        assert!(list[0].1.contains("\"file\""), "{list:?}");
        let run = json!({"op":"exec","command":"echo hello; exit 3","cwd":folder});
        let run = ask(&at, run, b"").await;
        assert_eq!(run[0].1.trim(), "hello");
        assert_eq!(
            run.last().unwrap(),
            &(b'r', json!({"exitCode":3}).to_string())
        );

        let waits = {
            let at = at.clone();
            tokio::spawn(async move { ask(&at, json!({"op":"over"}), b"").await })
        };
        let ending = visit.clone();
        let said = blocking(move || ending.end()).await.unwrap();
        assert_eq!(
            said,
            "Everything that the agent started on far has stopped."
        );
        assert!(waits.await.unwrap()[0].1.contains(&said));
        let late = ask(
            &at,
            json!({"op":"exec","command":"echo late","cwd":"/"}),
            b"",
        )
        .await;
        assert!(late[0].0 == b'e' && late[0].1.contains("ended"), "{late:?}");
        serving.abort();
        assert!(take(&folder, Ours::Tree).unwrap());
    }
}
