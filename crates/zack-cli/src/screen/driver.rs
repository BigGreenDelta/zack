//! The program that sees the screen and moves on it: `cua-driver` (https://github.com/trycua/cua, MIT), downloaded
//! once and unchanged when a person turns the screen of this computer on. Zack has no such code itself.
//!
//! It runs only while an agent has the screen, speaks MCP over its input and output, and keeps what it writes in
//! Zack's private folder. It sends nothing anywhere: no telemetry, no question for a newer version.
use super::session::Session;
use crate::{
    dir::Dir,
    door::own,
    error::{Context, Error, Result},
    keys, os,
    profile::Store,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::IsTerminal,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};
use zack_proto::screen::ScreenTool;

pub const VERSION: &str = "0.87.0";
/// From the release of this version, those without the libraries for other languages. A new version is a new number and
/// new digests.
const ARCHIVES: [(&str, &str, &str, &str); 6] = [
    (
        "linux",
        "x86_64",
        "linux-x86_64-cli.tar.gz",
        "cfa4e0088dd8d75933021a1335cbec99a426407a6001dcbfb1a716ba798eab64",
    ),
    (
        "linux",
        "aarch64",
        "linux-arm64-cli.tar.gz",
        "dd5edb532a7ce8b3697eb6ae3f4f3ef4cb17d09e2d13910e73fe57e2cb2ac409",
    ),
    (
        "macos",
        "aarch64",
        "darwin-arm64-cli.tar.gz",
        "0506b681f714c0c727137157a58694656a25fbce73f656868e006c4297c06f6f",
    ),
    (
        "macos",
        "x86_64",
        "darwin-x86_64-cli.tar.gz",
        "3c17574732e8de18e9f66f11b03c5017f807c3a559af9bc2ddb98394a6889d9e",
    ),
    (
        "windows",
        "x86_64",
        "windows-x86_64-cli.zip",
        "3318de3886c23a0724a31b163daf24260e8ccce78384299cb0e58ad6ea4bd03b",
    ),
    (
        "windows",
        "aarch64",
        "windows-arm64-cli.zip",
        "9f7c5beb86cb3dc838485ddb5a57bfaff46371f30893a62a574a2ca85da69eb0",
    ),
];
/// Written last, so what has it is complete.
const WHOLE: &str = "whole";
/// Many times what the largest one has.
const MAX_ARCHIVE: usize = 256 * 1024 * 1024;
const START: Duration = Duration::from_secs(20);
/// Twelve actions that each wait for something take their time.
const CALL: Duration = Duration::from_secs(90);
/// One answer with a picture.
const LONGEST: u64 = 32 * 1024 * 1024;

/// The archive for this kind of computer, and its digest.
fn archive() -> Option<(&'static str, &'static str)> {
    let here = (std::env::consts::OS, std::env::consts::ARCH);
    let found = ARCHIVES.iter().find(|a| (a.0, a.1) == here);
    found.map(|a| (a.2, a.3))
}
/// Where the program is below the folder that its archive was unpacked into.
fn below(archive: &str) -> PathBuf {
    let name = archive.trim_end_matches(".tar.gz").trim_end_matches(".zip");
    let folder = PathBuf::from(format!("cua-driver-rs-{VERSION}-{name}"));
    match std::env::consts::OS {
        "macos" => folder.join("CuaDriver.app/Contents/MacOS/cua-driver"),
        "windows" => folder.join("cua-driver.exe"),
        _ => "cua-driver".into(),
    }
}
/// Tests put a program of their own here. No released Zack looks.
#[cfg(debug_assertions)]
fn stand_in() -> Option<PathBuf> {
    std::env::var_os("ZACK_TEST_SCREEN_DRIVER").map(Into::into)
}
#[cfg(not(debug_assertions))]
fn stand_in() -> Option<PathBuf> {
    None
}
/// The program, if it is on this computer already.
pub fn installed(store: &Store) -> Result<PathBuf> {
    if let Some(program) = stand_in() {
        return Ok(program);
    }
    let missing = || Error::invalid("Run zack screen on at that computer first.");
    let (archive, digest) = archive().ok_or_else(missing)?;
    let place = store.home().private_child("screen")?;
    let place = place.private_child(format!("cua-driver-{VERSION}"))?;
    let whole = place
        .read_private(WHOLE)
        .is_ok_and(|w| *w == digest.as_bytes());
    whole
        .then(|| place.path().join(below(archive)))
        .ok_or_else(missing)
}
/// Downloads it the first time.
pub async fn install(store: &Store) -> Result<PathBuf> {
    // Two that start at once would unpack over each other.
    let _lock = store.lock_clients().await?;
    if let Ok(program) = installed(store) {
        return Ok(program);
    }
    let (archive, digest) = archive()
        .ok_or_else(|| Error::invalid("Zack cannot use the screen of this kind of computer."))?;
    let place = store.home().private_child("screen")?;
    let place = place.private_child(format!("cua-driver-{VERSION}"))?;
    let url = format!(
        "https://github.com/trycua/cua/releases/download/cua-driver-rs-v{VERSION}/cua-driver-rs-{VERSION}-{archive}"
    );
    unpack(&place, &url, digest).await?;
    own::write(&place, WHOLE, digest.as_bytes())?;
    installed(store)
}

/// Gets the archive and unpacks it here, if it is the one with this digest.
async fn unpack(place: &Dir, url: &str, digest: &str) -> Result<()> {
    let archive = url.rsplit('/').next().unwrap_or_default();
    let bytes = download(url).await?;
    if hex::encode(Sha256::digest(&bytes)) != digest {
        return Err(Error::invalid(
            "The download of cua-driver is not the one that belongs to this Zack. Nothing was installed.",
        ));
    }
    own::write(place, archive, &bytes)?;
    // Windows has `tar`, too, and it reads zip.
    let unpacked = Command::new(os::unpacker())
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
        false => Err(Error::invalid(
            "cua-driver could not be unpacked. Is the disk full?",
        )),
    }
}
async fn download(url: &str) -> Result<Vec<u8>> {
    let failed = |_| Error::Network("Zack could not get cua-driver from github.com.".into());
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
    let size = answer.content_length().unwrap_or(0);
    let much = match size {
        0 => String::new(),
        _ => format!(" ({} MB)", size / 1_000_000),
    };
    eprintln!("Getting cua-driver, which sees the screen, once{much}.");
    let (mut bytes, mut shown) = (vec![], 0);
    while let Some(chunk) = answer.chunk().await.map_err(failed)? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_ARCHIVE {
            return Err(Error::invalid("The download of cua-driver is too long."));
        }
        let percent = (bytes.len() as u64 * 100).checked_div(size).unwrap_or(0);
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

/// The program with everything off that would leave this computer, and nothing of Zack's in its reach.
fn command(program: &Path, home: &Path, session: &Session) -> Command {
    let mut command = Command::new(program);
    keys::strip_credentials(&mut command);
    command
        .envs(session.iter().map(|(name, value)| (name, value)))
        .env("DO_NOT_TRACK", "1")
        .env("CUA_DRIVER_RS_TELEMETRY_ENABLED", "0")
        .env("CUA_DRIVER_RS_UPDATE_CHECK", "0")
        .env("CUA_DRIVER_RS_HOME", home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command
}

/// It runs as long as this lives. What the agent opened stays open.
pub struct Driver {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    count: u64,
    #[cfg(target_os = "macos")]
    _screen: mac::Service,
}
impl Driver {
    /// `act`: more than looking, so programs may come to the front.
    pub async fn start(store: &Store, session: &Session, act: bool) -> Result<Self> {
        let program = installed(store)?;
        let home = store.home().private_child("screen")?;
        let home = home.private_child("state")?;
        let mut command = command(&program, home.path(), session);
        command.args(["mcp", "--image-format", "jpeg", "--image-quality", "75"]);
        // On a Mac the first one would run without the name that its person switched on.
        if act {
            command.arg(match cfg!(target_os = "macos") {
                true => "--allow-foreground",
                false => "--foreground",
            });
        }
        #[cfg(target_os = "macos")]
        let _screen = {
            let screen = mac::Service::start(&program, home.path(), session).await?;
            // Its person may have switched one off since.
            if !screen.stays_allowed().await {
                return Err(mac::closed());
            }
            command.arg("--socket").arg(screen.socket());
            screen
        };
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().at(program.display())?;
        let gone = || Error::invalid("cua-driver does not start.");
        let (to, from) = (child.stdin.take(), child.stdout.take());
        let mut driver = Self {
            to: to.ok_or_else(gone)?,
            from: BufReader::new(from.ok_or_else(gone)?),
            child,
            count: 0,
            #[cfg(target_os = "macos")]
            _screen,
        };
        let hello = json!({"protocolVersion":"2025-06-18","capabilities":{},
            "clientInfo":{"name":"zack","version":env!("CARGO_PKG_VERSION")}});
        let hello = driver.ask("initialize", hello);
        timeout(START, hello).await.map_err(|_| gone())??;
        let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        driver.say(&ready).await?;
        Ok(driver)
    }
    /// Returns once it runs no more.
    pub async fn end(mut self) {
        let _ = timeout(Duration::from_secs(5), self.child.kill()).await;
    }
    async fn say(&mut self, message: &Value) -> Result<()> {
        let line = format!("{message}\n");
        let said = self.to.write_all(line.as_bytes()).await;
        said.map_err(|_| ended())
    }
    async fn ask(&mut self, method: &str, params: Value) -> Result<Value> {
        self.count += 1;
        let id = self.count;
        self.say(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await?;
        loop {
            let mut line = vec![];
            let mut from = (&mut self.from).take(LONGEST);
            let read = from.read_until(b'\n', &mut line).await;
            if read.is_err() || line.last() != Some(&b'\n') {
                return Err(ended());
            }
            let Ok(mut answer) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if answer["id"] != id {
                continue;
            }
            return match answer["error"]["message"].as_str() {
                Some(why) => Err(Error::invalid(why)),
                None => Ok(answer["result"].take()),
            };
        }
    }
    /// What the tool says, as an MCP client gets it: text and pictures.
    pub async fn call(&mut self, tool: ScreenTool, args: &Map<String, Value>) -> Result<Value> {
        let params = json!({"name":tool.as_str(),"arguments":args});
        let answer = timeout(CALL, self.ask("tools/call", params)).await;
        let mut answer = answer
            .map_err(|_| Error::invalid(format!("The screen did not answer in time. {LOOK}")))??;
        let blocks = answer["content"].as_array_mut().map(std::mem::take);
        let blocks = blocks.unwrap_or_default().into_iter().filter_map(block);
        let mut blocks: Vec<Value> = blocks.collect();
        if cfg!(target_os = "macos") {
            blocks = explained(blocks);
        }
        Ok(json!({"content":blocks,"isError":answer["isError"] == true}))
    }
}
/// Whoever sends the same again may type it twice.
pub const LOOK: &str =
    "Nobody knows how far the last call got. Look at the screen first and go on from what you see.";
fn ended() -> Error {
    Error::invalid(format!("cua-driver ended. {LOOK}"))
}
/// Longer texts are cut. They are a list of everything on the screen, and `query` finds the right part.
const TEXT: usize = 24_000;
fn block(block: Value) -> Option<Value> {
    match block["type"].as_str()? {
        "text" => {
            let text = block["text"].as_str()?;
            let short: String = text.chars().take(TEXT).collect();
            let cut = short.len() < text.len();
            let more = if cut {
                "\n… cut here. Use query."
            } else {
                ""
            };
            Some(json!({"type":"text","text":short + more}))
        }
        "image" => Some(json!({"type":"image","data":block["data"],"mimeType":block["mimeType"]})),
        _ => None,
    }
}

/// The driver says no more than that when macOS keeps the picture from it.
const DARK: &str = "preview unavailable";
const NO_PICTURE: &str = "macOS gave no picture of this screen. Look once more. If it stays like this, tell your person: run zack screen on at that Mac and press Allow when macOS asks.";
/// Adds what helps to an answer without a picture.
fn explained(mut blocks: Vec<Value>) -> Vec<Value> {
    let dark = |b: &Value| b["text"].as_str().is_some_and(|t| t.contains(DARK));
    if blocks.iter().any(dark) {
        blocks.push(json!({"type":"text","text":NO_PICTURE}));
    }
    blocks
}

/// Since macOS 15, the first picture that a program takes needs one more yes, beside the two switches. The driver takes
/// none before that, so that the question does not come up in the middle of a job. With this it asks.
#[cfg(target_os = "macos")]
const ASKS: (&str, &str) = ("CUA_DRIVER_ALLOW_CAPTURE_CONSENT_ALERT", "1");
/// Whether the driver that listens in this folder takes a picture now.
#[cfg(any(target_os = "macos", all(test, unix)))]
async fn sees(program: &Path, home: &Path) -> bool {
    let mut look = command(program, home, &vec![]);
    look.args(["call", "get_desktop_state", r#"{"max_image_dimension":64}"#])
        .arg("--socket")
        .arg(home.join("s"))
        .stdout(Stdio::piped());
    let Ok(Ok(said)) = timeout(Duration::from_secs(30), look.output()).await else {
        return false;
    };
    let said: Value = serde_json::from_slice(&said.stdout).unwrap_or_default();
    said["screenshot_png_b64"]
        .as_str()
        .is_some_and(|picture| !picture.is_empty())
}
/// Lets the driver in `asks` bring up the question of macOS, until the one in `home`, which never asks, takes a picture.
#[cfg(any(target_os = "macos", all(test, unix)))]
async fn agreed(program: &Path, home: &Path, asks: &Path, patience: Duration) -> bool {
    let began = std::time::Instant::now();
    loop {
        sees(program, asks).await;
        if sees(program, home).await {
            return true;
        }
        if began.elapsed() > patience {
            return false;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// macOS gives the right to see and to press to a program and not to a user. `cua-driver` has to run as the program
/// that its person switched on in System Settings, so it starts itself anew under its own name and listens on a socket.
#[cfg(target_os = "macos")]
pub mod mac {
    use super::*;
    pub struct Service {
        child: Child,
        program: PathBuf,
        home: PathBuf,
        ended: bool,
    }
    impl Service {
        pub fn socket(&self) -> PathBuf {
            socket(&self.home)
        }
        pub async fn start(program: &Path, home: &Path, session: &Session) -> Result<Self> {
            // One that outlived its listener.
            stop(program, home).await;
            let mut service = command(program, home, session);
            service.arg("serve").arg("--socket").arg(socket(home));
            let child = service.spawn().at(program.display())?;
            let service = Self {
                child,
                program: program.into(),
                home: home.into(),
                ended: false,
            };
            for _ in 0..100 {
                if tokio::net::UnixStream::connect(service.socket())
                    .await
                    .is_ok()
                {
                    return Ok(service);
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(closed())
        }
        /// Returns once it was told to stop, so that the next one can start on the same socket.
        pub async fn end(mut self) {
            stop(&self.program, &self.home).await;
            self.ended = true;
        }
        /// Whether both switches are on.
        pub async fn allowed(&self) -> bool {
            let mut ask = command(&self.program, &self.home, &vec![]);
            ask.args(["permissions", "status", "--json", "--socket"])
                .arg(self.socket())
                .stdout(Stdio::piped());
            let Ok(Ok(said)) = timeout(Duration::from_secs(10), ask.output()).await else {
                return false;
            };
            let said: Value = serde_json::from_slice(&said.stdout).unwrap_or_default();
            said["accessibility"] == true && said["screen_recording"] == true
        }
        /// The same for one that just started, which needs a moment before it knows.
        pub async fn stays_allowed(&self) -> bool {
            for _ in 0..10 {
                if self.allowed().await {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            false
        }
        /// Takes a picture. If macOS does not let it, its person is asked, once and here.
        pub async fn sees(&self, store: &Store) -> Result<()> {
            if sees(&self.program, &self.home).await {
                return Ok(());
            }
            eprintln!(
                "macOS asks one more thing now: whether CuaDriver may take pictures of the screen without asking each time. Press Allow."
            );
            let asks = store.home().private_child("screen")?.private_child("ask")?;
            let switch = vec![(ASKS.0.into(), ASKS.1.into())];
            let _asks = Self::start(&self.program, asks.path(), &switch).await?;
            let patience = Duration::from_secs(120);
            match agreed(&self.program, &self.home, asks.path(), patience).await {
                true => Ok(()),
                false => Err(Error::invalid(
                    "macOS lets CuaDriver take no picture of this screen, so nothing was turned on. In System Settings, Privacy & Security, Screen & System Audio Recording, turn CuaDriver off and on. Then run zack screen on again and press Allow. If macOS does not ask, run this first: tccutil reset ScreenCapture com.trycua.driver",
                )),
            }
        }
    }
    pub fn closed() -> Error {
        Error::invalid(
            "This Mac does not let Zack see its screen. Its person has to run zack screen on there and follow what it says.",
        )
    }
    impl Drop for Service {
        fn drop(&mut self) {
            let _ = self.child.start_kill();
            // A second stop could reach the next one.
            if self.ended {
                return;
            }
            // It started itself anew, so the one above is not all.
            let mut stop = std::process::Command::new(&self.program);
            stop.arg("stop")
                .arg("--socket")
                .arg(self.socket())
                .env("DO_NOT_TRACK", "1")
                .env("CUA_DRIVER_RS_TELEMETRY_ENABLED", "0")
                .env("CUA_DRIVER_RS_UPDATE_CHECK", "0")
                .env("CUA_DRIVER_RS_HOME", &self.home)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if let Ok(mut stop) = stop.spawn() {
                std::thread::spawn(move || stop.wait());
            }
        }
    }
    async fn stop(program: &Path, home: &Path) {
        let mut stop = command(program, home, &vec![]);
        let stop = stop.arg("stop").arg("--socket").arg(socket(home)).status();
        let _ = timeout(Duration::from_secs(5), stop).await;
    }
    fn socket(home: &Path) -> PathBuf {
        home.join("s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_computer_has_its_own_program() {
        let mut seen = std::collections::BTreeSet::new();
        for (_, _, archive, digest) in ARCHIVES {
            assert!(digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(seen.insert(archive) && seen.insert(digest));
        }
        assert!(archive().is_some(), "the one that runs this test");
    }
    #[test]
    fn a_long_list_is_cut_and_a_picture_stays_whole() {
        let long = json!({"type":"text","text":"ä".repeat(TEXT + 1)});
        let cut = block(long).unwrap();
        assert!(cut["text"].as_str().unwrap().ends_with("Use query."));
        let picture =
            json!({"type":"image","data":"A".repeat(TEXT * 2),"mimeType":"image/jpeg","_meta":1});
        let kept = block(picture).unwrap();
        assert_eq!(kept["data"].as_str().unwrap().len(), TEXT * 2);
        assert!(kept.get("_meta").is_none());
        assert_eq!(block(json!({"type":"resource"})), None);
    }

    #[test]
    fn a_look_without_a_picture_says_what_to_do() {
        let text = |t: &str| json!({"type":"text","text":t});
        let dark = "preview unavailable. Observe again before deciding whether to retry.";
        let said = explained(vec![text("Windows: {}"), text(dark)]);
        assert_eq!(said[2], text(NO_PICTURE));
        let fine = vec![text("Current view 2")];
        assert_eq!(explained(fine.clone()), fine);
    }
    /// The stand-in takes a picture without asking only after the one that may ask got its yes.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_mac_is_ready_only_after_a_real_picture() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("zack-eye-{}", crate::proof::random_hex::<4>()));
        let (home, asks) = (root.join("state"), root.join("ask"));
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("driver");
        let script = r#"#!/bin/sh
[ "$1 $2" = "call get_desktop_state" ] && [ "$5" = "$CUA_DRIVER_RS_HOME/s" ] || exit 2
cd "${0%/*}" && echo "${CUA_DRIVER_RS_HOME##*/}" >> asked
[ "${CUA_DRIVER_RS_HOME##*/}" = ask ] && [ -e person ] && : > yes
[ -e yes ] || { echo '{"screenshot_error":{}}'; exit 1; }
echo '{"screenshot_png_b64":"QUJD"}'
"#;
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
        // Nobody presses Allow.
        assert!(!sees(&program, &home).await);
        assert!(!agreed(&program, &home, &asks, Duration::ZERO).await);
        // Somebody does.
        std::fs::write(root.join("person"), "").unwrap();
        assert!(!sees(&program, &home).await, "the one that never asks");
        assert!(agreed(&program, &home, &asks, Duration::ZERO).await);
        assert!(sees(&program, &home).await);
        let asked = std::fs::read_to_string(root.join("asked")).unwrap();
        assert_eq!(asked, "state\nask\nstate\nstate\nask\nstate\nstate\n");
        let _ = std::fs::remove_dir_all(root);
    }

    /// On a real Windows and a real Mac, in CI: the pinned program is downloaded, opens an editor, types and reads it
    /// back. Linux has more of it, see scripts/screen-test.sh.
    #[tokio::test]
    #[ignore = "downloads cua-driver and needs a screen"]
    async fn the_real_one_types_and_reads_it_back() {
        // Short, because a Mac allows 104 bytes for the name of a socket.
        let root = if cfg!(windows) {
            std::env::temp_dir()
        } else {
            "/tmp".into()
        };
        let root = root.join(format!("zs-{}", crate::proof::random_hex::<4>()));
        let store = Store::open(&root).unwrap();
        let program = install(&store).await.unwrap();
        println!("program: {}", program.display());
        // The step that switches the two rights on needs to know where it is.
        if std::env::var_os("ZACK_TEST_ONLY_INSTALL").is_some() {
            return;
        }
        // On a Mac that ends with a first picture, as for a person.
        super::super::set_up(&store).await.unwrap();
        let session = super::super::session::find().await.unwrap();
        let mut driver = Driver::start(&store, &session, true).await.unwrap();
        let args = |v: Value| v.as_object().unwrap().clone();
        // With two windows open, their list comes first and the view after it.
        let words = |v: &Value| {
            let blocks = v["content"].as_array().unwrap().iter();
            let texts: Vec<_> = blocks.filter_map(|b| b["text"].as_str()).collect();
            texts.join("\n")
        };
        if cfg!(target_os = "macos") {
            // Without a file TextEdit opens a list of files or an empty page, as it likes.
            let _ = std::process::Command::new("/usr/bin/open")
                .args(["-e", "/tmp/zack-screen.txt"])
                .status();
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        let editor = if cfg!(windows) { "notepad" } else { "TextEdit" };
        let launch = args(json!({"launch":editor}));
        let opened = driver.call(ScreenTool::Apps, &launch).await.unwrap();
        println!("opened: {}", words(&opened));
        let line = "Zack was here";
        let mut read = String::new();
        for _ in 0..12 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let mut seen = driver
                .call(ScreenTool::Computer, &Map::new())
                .await
                .unwrap();
            read = words(&seen);
            println!("sees: {read}");
            // Out of several windows an agent has to choose one, too.
            let windows = read.lines().find_map(|l| l.strip_prefix("Windows: "));
            let windows: Map<String, Value> = windows
                .and_then(|all| serde_json::from_str(all).ok())
                .unwrap_or_default();
            let named = |w: &Value| {
                w["title"]
                    .as_str()
                    .is_some_and(|t| t.contains("zack-screen"))
            };
            let ours = windows.iter().find(|(_, w)| named(w));
            if let Some((id, _)) = ours.filter(|_| windows.len() > 1) {
                let one = args(json!({"window":id.parse::<u64>().unwrap()}));
                seen = driver.call(ScreenTool::Computer, &one).await.unwrap();
                read = words(&seen);
                println!("sees in our window: {read}");
            }
            let picture = seen["content"].as_array().unwrap().iter();
            let mut picture = picture.filter(|b| b["type"] == "image");
            if read.contains(line) {
                let data = picture.next().expect("a picture")["data"].as_str().unwrap();
                assert!(data.len() > 1000);
                break;
            }
            let digits = read.split("view").nth(1).unwrap_or("");
            let digits = digits.trim_start_matches(|c: char| !c.is_ascii_digit());
            let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
            let Ok(view) = digits.parse::<u64>() else {
                continue;
            };
            let act = json!({"view":view,"actions":[{"insert":line}],"wait_ms":1000});
            let done = driver.call(ScreenTool::Computer, &args(act)).await.unwrap();
            println!("typed: {}", words(&done));
        }
        drop(driver);
        assert!(read.contains(line), "{read}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
