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
    door::{Ours, dir::Access, own, take, tree_digest},
    error::{Context, Error, Result},
    keys, os,
    profile::{Store, wait_lock},
    receipt::digest,
    road,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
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

/// Everything of the agent, in Zack's private folder.
pub const DIR: &str = "agent";
const VERSION: &str = "1.12.0";
/// Where it is once it is complete.
const PLACE: &str = "pi-1.12.0";
/// Where it is until then.
const UNFINISHED: &str = "pi-1.12.0.new";
/// How everything in `PLACE` looked when it was read last and was right.
const SEEN: &str = "pi-1.12.0.seen";
struct Archive {
    system: (&'static str, &'static str),
    name: &'static str,
    /// Of the archive in the release.
    digest: &'static str,
    /// Of what Zack makes of it, by `tree_digest`.
    tree: &'static str,
}
/// `scripts/hands-test/pins.py` prints both digests for a new version.
const ARCHIVES: [Archive; 6] = [
    Archive {
        system: ("linux", "x86_64"),
        name: "pi-linux-x64.tar.gz",
        digest: "993e539ef8b49a0b90e6ea2bf343521af1f340917e4bbeef66c30b71711a0966",
        tree: "b31fe8e03561835b3478c1c896ce6e6804f7096f6d672eabf870925680724bde",
    },
    Archive {
        system: ("linux", "aarch64"),
        name: "pi-linux-arm64.tar.gz",
        digest: "5c3c02ebf6df79153b7dba9642b57f42868e00bc6439f43c258b80bb6ac270b7",
        tree: "c12f907ef32c7a97a4057406e157e176ad6a0127da8ee03fa29f63e115c3d96f",
    },
    Archive {
        system: ("macos", "x86_64"),
        name: "pi-darwin-x64.tar.gz",
        digest: "9f80ba641a765dbc97279397f41b635e0a2888094fca70031c132852756e6bcb",
        tree: "42af7b12763400500c4621f38e4877f7c98ef76f04edd910f798e882c15f7156",
    },
    Archive {
        system: ("macos", "aarch64"),
        name: "pi-darwin-arm64.tar.gz",
        digest: "fbf4a8baf545d3f020c75f69bc4a4222ccad5c30a526c17d54716d7c7069f208",
        tree: "03b440652cbcb03efda14c3b66835a8aeb7f4dc50d637b57fcd087563f0df763",
    },
    Archive {
        system: ("windows", "x86_64"),
        name: "pi-windows-x64.zip",
        digest: "e5a6085dabaeb534bf3893efab2976c56513dc14b61434e8e70c62af624950ee",
        tree: "3625308563de9dae9a18047a28a68721723ba8e48a547517da2f816bd0092807",
    },
    Archive {
        system: ("windows", "aarch64"),
        name: "pi-windows-arm64.zip",
        digest: "db7358c9f332f7e722cc9fc5a28c399e9943cecac97562cb0a96e956890a29c1",
        tree: "e89e69078036c466822dea3194d840d76aa2090c931826a9ed67410f436fe046",
    },
];
/// Twice what the largest one has.
const MAX_ARCHIVE: u64 = 128 * 1024 * 1024;
/// What stands in the `package.json` of Pi, and what Zack puts there instead.
const THEIRS: &str = r#""configDir": ".pi""#;
const OURS: &str = "\"name\": \"zack\",\n\t\t\"configDir\": \".zack\"";
const SCRIPT: &str = include_str!("../assets/agent/zack.js");
/// One process at a time gets the agent.
const INSTALL_LOCK: &str = "install.lock";
/// A visit that begins and one that takes away old ones do not meet.
const VISITS_LOCK: &str = "visits.lock";
const WAIT: Duration = Duration::from_secs(90);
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
}

pub async fn run(store: Store, profile: Option<&str>, exe: &Path, args: Args) -> Result<u8> {
    let dir = store.home().private_child(DIR)?;
    let visits = dir.private_child("visits")?;
    {
        let _lock = wait_lock(&dir, VISITS_LOCK, WAIT).await?;
        forget_visits(&visits).await?;
    }
    let Some(on) = args.on else {
        let client = match who(&store, profile)? {
            Some(id) => Some(Client::open(store.clone(), &id)?),
            None => None,
        };
        let pi = install(&dir).await?;
        return at_home(&dir, &pi, client.as_ref(), exe).await;
    };
    let level = if args.look { Level::Look } else { Level::Work };
    let time = Duration::from_secs(args.hours * 3600);
    let on = road::name_of(&on)?;
    let id = store.select(profile)?;
    // The other side waits for no download, so the way opens after it.
    let pi = install(&dir).await?;
    let way = Way::to(&store, &id, exe, on, level, time)?;
    visit(&dir, &visits, &pi, on, level, time, way).await
}
/// The profile whose tools the agent gets. It also works for somebody who has no Zack yet.
fn who(store: &Store, profile: Option<&str>) -> Result<Option<String>> {
    if profile.is_none() && store.list()?.is_empty() {
        return Ok(None);
    }
    store.select(profile).map(Some)
}

/// The way to another computer: `zack on NAME -- zack hands …`, without the process in between. Who may go there is
/// decided over there, by the road.
struct Way {
    hands: Hands,
    /// What came beside the stream: why it does not open. Complete once the way is closed.
    said: std::sync::mpsc::Receiver<String>,
}
impl Way {
    fn to(
        store: &Store,
        id: &str,
        exe: &Path,
        on: &str,
        level: Level,
        time: Duration,
    ) -> Result<Self> {
        let seconds = time.as_secs().to_string();
        let line = ["zack", "hands", level.as_str(), &seconds].map(str::to_owned);
        let mut ssh = road::ssh_to(store, id, exe, on, true, &line)?;
        // Ctrl+C in this terminal is not for the way.
        let mut ssh = os::own_group(&mut ssh)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(road::no_ssh)?;
        let (Some(input), Some(output), Some(beside)) =
            (ssh.stdout.take(), ssh.stdin.take(), ssh.stderr.take())
        else {
            return Err(Error::invalid("ssh has no input and output."));
        };
        let (tell, said) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let mut beside = beside;
            let _ = beside.by_ref().take(4096).read_to_end(&mut text);
            let _ = tell.send(String::from_utf8_lossy(&text).into_owned());
            let _ = std::io::copy(&mut beside, &mut std::io::sink());
            let _ = ssh.wait();
        });
        let hands = Hands::new(input, output);
        Ok(Self { hands, said })
    }
    /// Why nobody answers over there.
    fn why(&self, on: &str, e: &Failure) -> Error {
        let said = self.said.recv_timeout(Duration::from_secs(2));
        let said = said.unwrap_or_default();
        // The road says it in a sentence. After that `ssh` says in its own words that the way is closed.
        let first = said.lines().map(str::trim).find(|line| !line.is_empty());
        Error::Network(match first {
            // It comes from another computer.
            Some(line) => line.chars().filter(|c| !c.is_control()).collect(),
            None => format!("{on} does not answer. {e}"),
        })
    }
}

// --- the program ---

/// Where Pi is. Downloads it the first time.
async fn install(dir: &Dir) -> Result<PathBuf> {
    let here = (std::env::consts::OS, std::env::consts::ARCH);
    let Some(archive) = ARCHIVES.iter().find(|a| a.system == here) else {
        return Err(Error::invalid(
            "There is no agent for this kind of computer.",
        ));
    };
    if dir.entry(PLACE).is_ok() {
        return checked(dir, archive.tree);
    }
    let _lock = match wait_lock(dir, INSTALL_LOCK, Duration::from_secs(1)).await {
        Ok(lock) => lock,
        Err(_) => {
            eprintln!("Another Zack is getting the agent. This one waits for it.");
            wait_lock(dir, INSTALL_LOCK, 10 * WAIT).await?
        }
    };
    if dir.entry(PLACE).is_err() {
        // Also what somebody left who was killed in the middle.
        let unfinished = dir.path().join(UNFINISHED);
        let clean = || take(&unfinished, Ours::Tree).at(unfinished.display());
        clean()?;
        let new = dir.private_child(UNFINISHED)?;
        let done = async {
            download(archive, &new).await?;
            unpack(dir, new, archive).await
        };
        if let Err(e) = done.await {
            clean()?;
            return Err(e);
        }
    }
    checked(dir, archive.tree)
}
/// Makes `PLACE` of an archive in `new`: all of it, or nothing. Takes `new`, because Windows moves no folder in which
/// this program holds something open.
async fn unpack(dir: &Dir, new: Dir, archive: &Archive) -> Result<()> {
    let failed = || Error::invalid("The agent could not be unpacked. Is the disk full?");
    // Only in the archives for Windows everything is at the top.
    let into = match archive.name.ends_with(".zip") {
        true => new.private_child("pi")?,
        false => new.clone(),
    };
    // Windows has `tar`, too, and it reads zip.
    let unpacked = tokio::process::Command::new(os::unpacker())
        .arg("-xf")
        .arg(new.path().join(archive.name))
        .arg("-C")
        .arg(into.path())
        .stdin(Stdio::null())
        .status()
        .await
        .at("tar")?;
    if !unpacked.success() {
        return Err(failed());
    }
    drop(into);
    own::remove(&new, archive.name).at(archive.name)?;
    let pi = new.child("pi")?;
    let package = pi.path().join("package.json");
    let theirs = std::fs::read_to_string(&package).at(package.display())?;
    let ours = theirs.replacen(THEIRS, OURS, 1);
    own::write(&pi, "package.json", ours.as_bytes())?;
    drop(pi);
    if tree_digest(new.path()).at(new.path().display())? != archive.tree {
        return Err(failed());
    }
    drop(new);
    own::rename(dir, UNFINISHED, PLACE).at(PLACE)
}
/// Pi, if every file of it is the one that Zack put there. Reading them takes a moment, so it only happens when one of
/// them, its time or its place on the disk is another one than the last time.
fn checked(dir: &Dir, tree: &str) -> Result<PathBuf> {
    let place = dir.child(PLACE)?;
    let place = place.path();
    let now = stamps(place).at(place.display())?;
    let seen = dir.read_private(SEEN);
    if !seen.is_ok_and(|seen| *seen == now.as_bytes()) {
        if tree_digest(place).at(place.display())? != tree {
            return Err(Error::invalid(format!(
                "Somebody changed the agent in {}, so it does not start. Delete that folder, then Zack gets it again.",
                place.display()
            )));
        }
        own::write(dir, SEEN, now.as_bytes())?;
    }
    Ok(place.join("pi").join(match cfg!(windows) {
        true => "pi.exe",
        false => "pi",
    }))
}
/// One word that changes whenever something below this folder does.
fn stamps(root: &Path) -> std::io::Result<String> {
    let mut found = vec![];
    let mut open = vec![root.to_owned()];
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            let (is_dir, stamp) = os::stamp(&path)?;
            found.push(format!("{} {stamp}", path.display()));
            if is_dir {
                open.push(path);
            }
        }
    }
    found.sort();
    Ok(digest(found.join("\n").as_bytes()))
}
async fn download(archive: &Archive, new: &Dir) -> Result<()> {
    let name = archive.name;
    let url = format!("https://github.com/earendil-works/pi/releases/download/v{VERSION}/{name}");
    let failed = |_| Error::Network("The agent could not be downloaded from github.com.".into());
    let client = zack_proto::http::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(failed)?;
    let answer = client.get(url).send().await;
    let mut answer = answer
        .and_then(reqwest::Response::error_for_status)
        .map_err(failed)?;
    let mut progress = Progress::of(answer.content_length());
    eprintln!("{}", progress.begins());
    let mut file = new.private_file(name, Access::New)?;
    let mut sum = Sha256::new();
    while let Some(chunk) = answer.chunk().await.map_err(failed)? {
        file.write_all(&chunk).at(name)?;
        sum.update(&chunk);
        let news = progress.more(chunk.len() as u64);
        if progress.got > MAX_ARCHIVE {
            break;
        }
        if let (Some(news), true) = (news, std::io::stderr().is_terminal()) {
            eprint!("\r{news}");
        }
    }
    if std::io::stderr().is_terminal() {
        eprintln!();
    }
    file.sync_all().at(name)?;
    match hex::encode(sum.finalize()) == archive.digest {
        true => Ok(()),
        false => Err(Error::invalid(
            "The download of the agent is not the one that belongs to this Zack. Nothing was installed.",
        )),
    }
}
/// What the person sees of a download. Not every server says how much there is.
struct Progress {
    size: Option<u64>,
    got: u64,
    shown: u64,
}
impl Progress {
    fn of(size: Option<u64>) -> Self {
        Self {
            size: size.filter(|size| *size > 0),
            got: 0,
            shown: 0,
        }
    }
    fn begins(&self) -> String {
        match self.size {
            Some(size) => format!("Getting the agent, once ({} MB).", size / 1_000_000),
            None => "Getting the agent, once.".into(),
        }
    }
    fn more(&mut self, bytes: u64) -> Option<String> {
        self.got += bytes;
        let (now, unit) = match self.size {
            Some(size) => (self.got * 100 / size, "%"),
            None => (self.got / 1_000_000, "MB"),
        };
        (now > self.shown).then(|| {
            self.shown = now;
            format!("{now} {unit}")
        })
    }
}

// --- on this computer ---

async fn at_home(dir: &Dir, pi: &Path, client: Option<&Client>, exe: &Path) -> Result<u8> {
    let mut command = agent(dir, pi, client.map(|client| (client, exe)))?;
    // `zack.js` keeps the one shell that this computer has.
    let tools = match cfg!(windows) {
        true => "read,bash,powershell,edit,write",
        false => "read,bash,edit,write",
    };
    command.arg("--tools").arg(match client {
        Some(_) => format!("{tools},mcp__zack__*"),
        None => tools.into(),
    });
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
        let heard = stop == os::Stop::Interrupt && std::io::stdin().is_terminal();
        if let (Some(pid), false) = (child.id(), heard) {
            os::pass_on(stop, pid).await;
        }
    }
}

// --- on another computer ---

/// Takes away what a visit left that was killed.
async fn forget_visits(visits: &Dir) -> Result<()> {
    for name in visits.names()? {
        let place = visits.path().join(name);
        if os::connect(&os::line_in(&place)).await.is_err() {
            os::unbind_in(&place);
            take(&place, Ours::Tree).at(place.display())?;
        }
    }
    Ok(())
}

/// What the agent on this side may ask, and what it hears.
struct Visit {
    on: String,
    hands: Hands,
    /// It writes and runs nothing, whatever the other computer would allow.
    look: bool,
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
    level: Level,
    time: Duration,
    way: Way,
) -> Result<u8> {
    let begun = Clock::now();
    let hands = way.hands.clone();
    let hello = {
        let hands = hands.clone();
        blocking(move || hands.hello()).await?
    };
    let hello = hello.map_err(|e| way.why(on, &e))?;
    let time = match hello["secondsLeft"].as_u64() {
        Some(left) => time.min(Duration::from_secs(left)),
        None => time,
    };
    // What the agent puts aside belongs to the other computer, so it goes at the end.
    let (own, mut listener) = {
        let _lock = wait_lock(dir, VISITS_LOCK, WAIT).await?;
        let own = visits.private_child(&uuid::Uuid::new_v4().simple().to_string()[..12])?;
        let listener = os::bind_in(own.path())?;
        (own, listener)
    };
    let look = level == Level::Look || hello["level"] == Level::Look.as_str();
    let level = if look { Level::Look } else { level };
    let ends = SystemTime::now() + time;
    let ends = ends
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let told = json!({"socket":os::line_in(own.path()),"tmp":own.path(),"on":on,"ends":ends.as_millis() as u64,"level":level.as_str(),
        "os":hello["os"],"home":hello["home"],"shell":hello["shell"]});
    let mut command = agent(dir, pi, None)?;
    command
        .args(["--no-session", "--no-context-files", "--tools"])
        .arg(match hello["shell"].as_str() {
            _ if look => "read,ls",
            Some("powershell") => "read,powershell,edit,write",
            _ => "read,bash,edit,write",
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
        look,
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
    os::unbind_in(own.path());
    take(own.path(), Ours::Tree).at(own.path().display())?;
    print_line(&message)?;
    code
}
async fn blocking<T: Send + 'static>(act: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    let done = tokio::task::spawn_blocking(act).await;
    done.map_err(|_| Error::invalid("internal task"))
}

/// What the agent may ask where it only looks.
const READS: [&str; 5] = ["read", "entries", "lstat", "realpath", "listFiles"];
/// Bytes of a file in one message.
const PIECE: usize = 64 * 1024;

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
        let gone = || gone.load(Ordering::SeqCst);
        let aborted = || Failure::new("aborted", "aborted");
        let op = question["op"].as_str().unwrap_or_default();
        if op == "over" {
            while !hands.is_over() {
                if gone() {
                    return Err(aborted());
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            return Ok(json!({"message":self.said(hands.wait())}));
        }
        if self.closed.load(Ordering::SeqCst) || self.late() {
            return Err(Failure::new("ended", "the time is over"));
        }
        if self.look && !READS.contains(&op) {
            return Err(Failure::new("EPERM", "Here it may only look."));
        }
        match op {
            // As far as the agent listens, and not beyond `max`.
            "read" => {
                let mut room = question["max"].as_u64().unwrap_or(u64::MAX);
                hands.read_to(path(), |part| {
                    let part = &part[..part.len().min(usize::try_from(room).unwrap_or(usize::MAX))];
                    room -= part.len() as u64;
                    part.chunks(PIECE)
                        .all(|piece| !gone() && output(piece.to_vec()))
                        && room > 0
                })?;
                match gone() {
                    true => Err(aborted()),
                    false => Ok(json!({})),
                }
            }
            "write" => hands
                .write_while(path(), &content, || !gone())
                .map(|()| json!({})),
            "entries" => hands
                .entries(path())
                .map(|entries| json!({"entries":entries})),
            _ => {
                let call = hands.start(question, content)?;
                loop {
                    match call.next_within(Duration::from_millis(200)) {
                        // Whoever drops a call stops it over there.
                        None if gone() => return Err(aborted()),
                        None => {}
                        Some(Ok(Event::Event(frame))) => {
                            if !output(frame.payload) {
                                return Err(aborted());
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
        assert!(ARCHIVES.iter().any(|a| a.system == here));
        for archive in ARCHIVES {
            assert_eq!((archive.digest.len(), archive.tree.len()), (64, 64));
            let windows = archive.system.0 == "windows";
            assert_eq!(archive.name.ends_with(".zip"), windows);
        }
        for name in [PLACE, UNFINISHED, SEEN] {
            assert!(name.starts_with(&format!("pi-{VERSION}")));
        }
    }

    /// An empty store in a folder of its own, which goes at the end.
    struct Own(PathBuf, Store);
    impl Own {
        fn new() -> Self {
            let name = format!("zack-agent-test-{}", uuid::Uuid::new_v4().simple());
            let at = std::env::temp_dir().join(name);
            std::fs::create_dir(&at).unwrap();
            // A store wants no folder that others may write to.
            #[cfg(unix)]
            {
                let private = std::os::unix::fs::PermissionsExt::from_mode(0o700);
                std::fs::set_permissions(&at, private).unwrap();
            }
            let store = Store::open(at.join("zack")).unwrap();
            Self(at, store)
        }
        fn dir(&self) -> Dir {
            self.1.home().private_child(DIR).unwrap()
        }
    }
    impl Drop for Own {
        fn drop(&mut self) {
            let _ = take(&self.0, Ours::Tree);
        }
    }

    #[tokio::test]
    async fn an_agent_that_somebody_changed_does_not_start() {
        let own = Own::new();
        let dir = own.dir();
        let pi = dir.private_child(PLACE).unwrap();
        let pi = pi.private_child("pi").unwrap();
        let program = pi.path().join(if cfg!(windows) { "pi.exe" } else { "pi" });
        // One that only has our name.
        let package = r#"{"piConfig":{"name":"zack"}}"#;
        own::write(&pi, "package.json", package.as_bytes()).unwrap();
        std::fs::write(&program, "fake").unwrap();
        assert!(install(&dir).await.is_err());

        let place = dir.path().join(PLACE);
        let tree = tree_digest(&place).unwrap();
        assert_eq!(checked(&dir, &tree).unwrap(), program);
        let seen = std::fs::read(dir.path().join(SEEN)).unwrap();
        assert_eq!(checked(&dir, &tree).unwrap(), program);
        // As long as before and with the old time.
        let time = std::fs::metadata(&program).unwrap().modified().unwrap();
        let write = |text: &str| {
            std::thread::sleep(Duration::from_millis(20));
            std::fs::write(&program, text).unwrap();
            let file = std::fs::File::options().write(true).open(&program);
            file.unwrap().set_modified(time).unwrap();
        };
        write("evil");
        assert!(checked(&dir, &tree).is_err());
        write("fake");
        checked(&dir, &tree).unwrap();
        assert_ne!(std::fs::read(dir.path().join(SEEN)).unwrap(), seen);
        // What it loads counts like the program itself.
        std::fs::write(pi.path().join("more.node"), "x").unwrap();
        assert!(checked(&dir, &tree).is_err());
        own::remove(&pi, "more.node").unwrap();
        checked(&dir, &tree).unwrap();
        let elsewhere = own.0.join("elsewhere");
        std::fs::write(&elsewhere, "fake").unwrap();
        own::remove(&pi, program.file_name().unwrap()).unwrap();
        // Not every account of Windows may make one.
        if os::symlink(&elsewhere, &program).is_ok() {
            assert!(checked(&dir, &tree).is_err());
        }
    }

    #[tokio::test]
    async fn an_archive_is_there_as_a_whole_or_not_at_all() {
        let own = Own::new();
        let dir = own.dir();
        let from = own.0.join("from").join("pi");
        std::fs::create_dir_all(&from).unwrap();
        let bytes: Vec<u8> = (0..400_000u32).flat_map(u32::to_le_bytes).collect();
        std::fs::write(from.join("pi"), bytes).unwrap();
        std::fs::write(from.join("package.json"), format!("{{{THEIRS}}}")).unwrap();
        let packed = own.0.join("pi.tar.gz");
        let mut tar = std::process::Command::new(os::unpacker());
        tar.arg("-czf")
            .arg(&packed)
            .arg("-C")
            .arg(own.0.join("from"));
        assert!(tar.arg("pi").status().unwrap().success());
        let packed = std::fs::read(packed).unwrap();
        std::fs::write(from.join("package.json"), format!("{{{OURS}}}")).unwrap();
        let tree = tree_digest(&own.0.join("from")).unwrap();
        let archive = |tree: &str| Archive {
            system: ("", ""),
            name: "pi.tar.gz",
            digest: "",
            tree: tree.to_owned().leak(),
        };
        let place = dir.path().join(PLACE);
        for (bytes, tree) in [
            (&packed[..packed.len() / 2], tree.as_str()),
            (&packed[..], "another"),
        ] {
            let new = dir.private_child(UNFINISHED).unwrap();
            own::write(&new, "pi.tar.gz", bytes).unwrap();
            assert!(unpack(&dir, new, &archive(tree)).await.is_err());
            assert!(!place.exists());
            take(&dir.path().join(UNFINISHED), Ours::Tree).unwrap();
        }
        let new = dir.private_child(UNFINISHED).unwrap();
        own::write(&new, "pi.tar.gz", &packed).unwrap();
        unpack(&dir, new, &archive(&tree)).await.unwrap();
        checked(&dir, &tree).unwrap();
        assert!(!dir.path().join(UNFINISHED).exists());
    }

    #[test]
    fn a_download_says_only_what_is_known() {
        let mut progress = Progress::of(Some(59_087_655));
        assert_eq!(progress.begins(), "Getting the agent, once (59 MB).");
        assert_eq!(progress.more(1000), None);
        assert_eq!(progress.more(30_000_000).unwrap(), "50 %");
        for size in [None, Some(0)] {
            let mut progress = Progress::of(size);
            assert_eq!(progress.begins(), "Getting the agent, once.");
            assert_eq!(progress.more(1000), None);
            assert_eq!(progress.more(5_000_000).unwrap(), "5 MB");
        }
    }

    #[tokio::test]
    async fn only_a_person_without_zack_starts_without_its_tools() {
        let own = Own::new();
        let store = &own.1;
        assert_eq!(who(store, None).unwrap(), None);
        assert!(who(store, Some("missing")).is_err());
        let (one, two) = ("one-01234567", "two-01234567");
        let make = async |id: &str| {
            let lock = store.lock(id).await.unwrap();
            own::write(lock.dir(), "profile.json", b"{}").unwrap();
        };
        make(one).await;
        assert_eq!(who(store, None).unwrap().unwrap(), one);
        make(two).await;
        let error = who(store, None).unwrap_err().to_string();
        assert!(
            error.contains("--profile") && error.contains(two),
            "{error}"
        );
        assert!(who(store, Some("missing")).is_err());
    }

    /// What `zack.js` finds: a visit at work in this folder, and the task that serves it.
    fn serve(
        folder: &Path,
        look: bool,
        closed: Arc<AtomicBool>,
    ) -> (Arc<Visit>, tokio::task::JoinHandle<()>) {
        let (far_input, near_output) = std::io::pipe().unwrap();
        let (near_input, far_output) = std::io::pipe().unwrap();
        let session = zack_hands::Session::new(Level::Work, None);
        std::thread::spawn(move || session.serve(far_input, far_output));
        let visit = Arc::new(Visit {
            on: "far".into(),
            hands: Hands::new(Gated(near_input, closed), near_output),
            look,
            begun: Clock::now(),
            time: Duration::from_secs(60),
            closed: AtomicBool::new(false),
        });
        let mut listener = os::bind_in(folder).unwrap();
        let host = visit.clone();
        let serving = tokio::spawn(async move {
            while let Ok(line) = os::accept(&mut listener).await {
                tokio::spawn(host.clone().answer(line));
            }
        });
        (visit, serving)
    }
    /// A link that lets nothing through while it is closed.
    struct Gated(std::io::PipeReader, Arc<AtomicBool>);
    impl Read for Gated {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let read = self.0.read(buffer)?;
            while self.1.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(read)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_folder_far_down_and_a_level_that_is_kept_here_too() {
        let own = Own::new();
        let deep = own.0.join("d".repeat(80));
        std::fs::create_dir(&deep).unwrap();
        let folder = deep.join(&uuid::Uuid::new_v4().simple().to_string()[..12]);
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("file"), "words").unwrap();
        let (visit, serving) = serve(&folder, true, Default::default());
        let at = os::line_in(&folder);
        for (max, words) in [(json!(null), "words"), (json!(2), "wo")] {
            let read = json!({"op":"read","path":folder.join("file"),"max":max});
            let heard = ask(&at, read, b"").await;
            assert_eq!(heard, [(b'o', words.into()), (b'r', "{}".into())]);
        }
        // The other computer would do both.
        for (op, path) in [("write", folder.join("new")), ("mkdir", folder.join("new"))] {
            let refused = ask(&at, json!({"op":op,"path":path}), b"x").await;
            assert!(refused[0].1.contains("EPERM"), "{refused:?}");
        }
        assert!(!folder.join("new").exists());
        serving.abort();
        let _ = serving.await;
        os::unbind_in(&folder);
        // Windows takes a pipe away a moment after its last end is closed.
        for _ in 0..500 {
            if !at.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!at.exists());
        #[cfg(unix)]
        assert!(!at.parent().unwrap().exists() || at.parent() == Some(&folder));
        visit.end();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_large_file_stays_as_it_is_when_the_agent_hangs_up_in_the_middle() {
        let own = Own::new();
        let file = own.0.join("file");
        std::fs::write(&file, "old").unwrap();
        let closed = Arc::new(AtomicBool::new(false));
        let (visit, _serving) = serve(&own.0, false, closed.clone());
        let hello = visit.hands.clone();
        blocking(move || hello.hello().unwrap()).await.unwrap();
        let at = os::line_in(&own.0);
        let mut line = os::connect(&at).await.unwrap();
        // The far side hears the first piece, and its answer does not come through yet.
        closed.store(true, Ordering::SeqCst);
        let write = json!({"op":"write","path":file}).to_string();
        for (letter, bytes) in [(b'q', write.as_bytes()), (b'd', &vec![b'n'; 3 << 20])] {
            line.write_u32(bytes.len() as u32 + 1).await.unwrap();
            line.write_u8(letter).await.unwrap();
            line.write_all(bytes).await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        drop(line);
        tokio::time::sleep(Duration::from_millis(500)).await;
        closed.store(false, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert_eq!(std::fs::read(&file).unwrap(), b"old");
        // The piece that it had is gone, too.
        let hands = visit.hands.clone();
        let commit = move || hands.ask(json!({"op":"commit","handle":1}), vec![]);
        let refused = blocking(commit).await.unwrap().err().unwrap();
        assert_eq!(refused.code, "EBADF");
        visit.end();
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
        let (visit, serving) = serve(&folder, false, Default::default());
        let at = os::line_in(&folder);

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
