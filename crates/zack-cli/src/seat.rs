//! Which session of which agent client is behind a process, from facts and never from a guess.
//!
//! Claude Code keeps its MCP servers running through `/clear` and `/resume`, so the session id it
//! gave them at the start goes stale. Its own registry, the source of `claude agents --json`, says
//! which session a process shows right now. Codex and OpenCode name the session in every call.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};
use zack_proto::{Id, Presence};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Host {
    Claude,
    Codex,
    Opencode,
}
impl Host {
    /// From the name a client gives itself when it connects.
    pub fn of_client(name: &str) -> Option<Self> {
        match name {
            "claude-code" => Some(Self::Claude),
            "codex-mcp-client" => Some(Self::Codex),
            "opencode" => Some(Self::Opencode),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Opencode => "OpenCode",
        }
    }
    pub fn command(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
        }
    }
    /// The variable that moves the client's own folder.
    pub fn config_var(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("CLAUDE_CONFIG_DIR"),
            Self::Codex => Some("CODEX_HOME"),
            Self::Opencode => None,
        }
    }
}

/// One session and what it takes to start it again. Holds no secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    pub host: Host,
    pub session: String,
    /// The folder the session works in.
    pub dir: PathBuf,
    /// Only if the client was started with a folder of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<PathBuf>,
    /// Where the client's command is found. A service has a shorter one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Another program runs this session and shows it to the person.
    #[serde(default)]
    pub hosted: bool,
    /// The computer it is on, because people keep their settings in synced folders.
    #[serde(default)]
    pub machine: String,
    /// OpenCode: the server that held the session when it asked, see `server`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}
/// What the session's own record says about a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    Told,
    /// The record can be read and does not have it.
    NotTold,
    /// No record, or one in a form that this version does not know.
    Unknown,
}
impl Seat {
    /// The id under which the server knows this session.
    pub fn id(&self) -> Id {
        let session = &self.session;
        let named = || digest(&format!("{}:{session}", self.host.command()));
        session.parse().unwrap_or_else(|_| named())
    }
    pub fn config_dir(&self) -> Option<PathBuf> {
        let below = |name| std::env::home_dir().map(|h| h.join(name));
        match self.host {
            Host::Claude => self.config.clone().or_else(|| below(".claude")),
            Host::Codex => self.config.clone().or_else(|| below(".codex")),
            Host::Opencode => None,
        }
    }
    /// Whether some process has this session open. `None` if that cannot be known.
    pub fn open(&self) -> Option<bool> {
        match self.host {
            Host::Claude => {
                let entries = claude_entries(&self.config_dir()?)?;
                Some(entries.iter().any(|e| e.session == self.session))
            }
            // Codex holds this file locked while a thread is loaded for writing.
            Host::Codex => {
                let name = format!("thread-writer-locks/{}.lock", self.session);
                match fs::File::open(self.config_dir()?.join(name)) {
                    Ok(file) => Some(matches!(
                        file.try_lock_shared(),
                        Err(fs::TryLockError::WouldBlock)
                    )),
                    Err(_) => Some(false),
                }
            }
            Host::Opencode => {
                let known = self.server.as_deref()?;
                let pid = known.split(' ').next()?.parse().ok()?;
                Some(server(pid).as_deref() == Some(known))
            }
        }
    }
    /// Length of the session's own record. `None` if this folder does not know the session.
    pub fn size(&self) -> Option<u64> {
        Some(fs::metadata(self.record()?).ok()?.len())
    }
    /// Whether that record says after this position that the session was told this.
    pub fn told(&self, text: &str, from: u64) -> Proof {
        let file = self.record().and_then(|path| fs::File::open(path).ok());
        file.map_or(Proof::Unknown, |file| search(file, text, from))
    }
    fn record(&self) -> Option<PathBuf> {
        let config = self.config_dir()?;
        match self.host {
            Host::Claude => {
                let name = format!("{}.jsonl", self.session);
                let projects = fs::read_dir(config.join("projects")).ok()?;
                projects
                    .flatten()
                    .map(|dir| dir.path().join(&name))
                    .find(|path| path.is_file())
            }
            Host::Codex => {
                let end = format!("-{}.jsonl", self.session);
                find(&config.join("sessions"), &end, 4)
            }
            Host::Opencode => None,
        }
    }
}
fn search(mut file: fs::File, text: &str, from: u64) -> Proof {
    let length = file.metadata().map_or(0, |m| m.len());
    if length == from {
        return Proof::NotTold;
    }
    // A shorter record was written anew.
    let start = if length > from { from } else { 0 };
    // The older part only shows whether this version can read what people say in it.
    let mut readable = false;
    let mut at = 0;
    let mut line = vec![];
    if file.seek(SeekFrom::Start(0)).is_err() {
        return Proof::Unknown;
    }
    let mut file = BufReader::new(file);
    loop {
        line.clear();
        match file.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(n) => at += n as u64,
            Err(_) => return Proof::Unknown,
        }
        let has = at > start && contains(&line, text.as_bytes());
        if !has && readable {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let said = said(&value);
        readable |= said.is_some();
        if has && said.is_some_and(|said| said.contains(text)) {
            return Proof::Told;
        }
    }
    match readable {
        true => Proof::NotTold,
        false => Proof::Unknown,
    }
}
fn contains(line: &[u8], text: &[u8]) -> bool {
    line.windows(text.len()).any(|w| w == text)
}
/// What this line says to the agent. An agent can repeat what it read, and that does not count.
fn said(value: &Value) -> Option<String> {
    // Claude: {"type":"user","message":{"role":"user",..}}, or a message queued while it worked.
    // Codex: {"type":"response_item","payload":{"role":"user",..}}
    if value["message"]["role"] == "user" {
        return Some(value["message"]["content"].to_string());
    }
    if value["payload"]["role"] == "user" {
        return Some(value["payload"]["content"].to_string());
    }
    (value["attachment"]["type"] == "queued_command")
        .then(|| value["attachment"]["prompt"].to_string())
}
/// The first file below `dir` with this ending.
fn find(dir: &Path, end: &str, depth: u8) -> Option<PathBuf> {
    let mut below = vec![];
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().ends_with(end) {
            return Some(path);
        }
        if depth > 1 && entry.file_type().is_ok_and(|t| t.is_dir()) {
            below.push(path);
        }
    }
    // Newer sessions are in later folders.
    below.sort();
    below.iter().rev().find_map(|d| find(d, end, depth - 1))
}

/// What Claude Code says about one of its running processes.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub pid: u32,
    #[serde(rename = "sessionId")]
    pub session: String,
    pub cwd: PathBuf,
    #[serde(default)]
    pub status: String,
    /// `permission prompt`, `input needed` and others, while the status is `waiting`.
    #[serde(default)]
    pub waiting_for: Option<String>,
    #[serde(default)]
    proc_start: Option<String>,
}
impl Entry {
    pub fn presence(&self) -> Presence {
        match &*self.status {
            "busy" => Presence::Working,
            "waiting" => Presence::WaitingForHuman,
            _ => Presence::Idle,
        }
    }
    /// The entry of a process that died stays behind, and its number can be used again.
    fn alive(&self) -> bool {
        match (started(self.pid), &self.proc_start) {
            (Started::At(now), Some(then)) => now == *then,
            (Started::No, _) => false,
            _ => true,
        }
    }
}
/// Names this computer in private files of this computer. Empty if the system has no such id.
pub fn machine() -> &'static str {
    static MACHINE: OnceLock<String> = OnceLock::new();
    MACHINE.get_or_init(|| {
        let id = match cfg!(target_os = "macos") {
            true => {
                let mut sysctl = Command::new("/usr/sbin/sysctl");
                let out = sysctl.args(["-n", "kern.uuid"]).output();
                out.ok().and_then(|o| String::from_utf8(o.stdout).ok())
            }
            false => fs::read_to_string("/etc/machine-id").ok(),
        };
        let id = id.filter(|id| !id.trim().is_empty());
        // The id itself is meant to stay where it is.
        id.map(|id| digest(&format!("zack:{}", id.trim())).simple().to_string())
            .unwrap_or_default()
    })
}
fn digest(text: &str) -> Id {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(text);
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    uuid::Builder::from_custom_bytes(bytes).into_uuid()
}
enum Started {
    At(String),
    /// It runs, and this system does not tell since when.
    Unknown,
    No,
}
fn stat(pid: u32) -> Option<Vec<String>> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name before the last bracket can hold anything.
    let fields = text.rsplit_once(')')?.1.split_whitespace();
    Some(fields.map(str::to_owned).collect())
}
fn started(pid: u32) -> Started {
    if cfg!(target_os = "linux") {
        return match stat(pid).and_then(|f| f.get(19).cloned()) {
            Some(at) => Started::At(at),
            None => Started::No,
        };
    }
    match ps(pid, "pid=") {
        Some(_) => Started::Unknown,
        None => Started::No,
    }
}
fn ps(pid: u32, what: &str) -> Option<String> {
    let args = ["-o", what, "-p", &pid.to_string()];
    let out = Command::new("ps").args(args).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !text.is_empty()).then_some(text)
}
fn parent(pid: u32) -> Option<u32> {
    let id = match cfg!(target_os = "linux") {
        true => stat(pid)?.get(1)?.parse().ok()?,
        false => ps(pid, "ppid=")?.parse().ok()?,
    };
    (id > 1).then_some(id)
}
/// Our parent first. A client can start this process through a shell or a wrapper.
fn ancestors() -> Vec<u32> {
    let first = Some(std::os::unix::process::parent_id());
    std::iter::successors(first, |pid| parent(*pid))
        .take(4)
        .collect()
}

/// `None` when this Claude Code keeps no such registry.
fn claude_entries(config: &Path) -> Option<Vec<Entry>> {
    let files = fs::read_dir(config.join("sessions")).ok()?;
    let entries = files
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|f| serde_json::from_slice::<Entry>(&fs::read(f.path()).ok()?).ok())
        .filter(Entry::alive)
        .collect();
    Some(entries)
}
/// The supported way to the same facts. Starts a process, so it is only the second choice.
fn claude_agents() -> Vec<Entry> {
    let out = Command::new("claude")
        .args(["agents", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    out.ok()
        .and_then(|out| serde_json::from_slice(&out.stdout).ok())
        .unwrap_or_default()
}
fn var(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}
/// The session that the Claude Code above this process shows at this moment.
pub fn claude_now(thorough: bool) -> Option<(Seat, Entry)> {
    let config = var("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    let mut seat = Seat {
        host: Host::Claude,
        session: String::new(),
        dir: PathBuf::new(),
        config,
        path: var("PATH").and_then(|p| p.into_string().ok()),
        hosted: hosted(Host::Claude),
        machine: machine().into(),
        server: None,
    };
    let above = ancestors();
    let mine = |entries: Vec<Entry>| {
        above
            .iter()
            .find_map(|pid| entries.iter().find(|e| e.pid == *pid).cloned())
    };
    let entry = mine(claude_entries(&seat.config_dir()?).unwrap_or_default())
        .or_else(claude_unlisted)
        .or_else(|| thorough.then(claude_agents).and_then(mine))?;
    seat.session.clone_from(&entry.session);
    seat.dir.clone_from(&entry.cwd);
    Some((seat, entry))
}
/// `claude -p` is in no registry. It has no window in which somebody could switch to another
/// session, so there the id from its start stays true.
fn claude_unlisted() -> Option<Entry> {
    var("CLAUDE_CODE_ENTRYPOINT").filter(|v| v != "cli")?;
    let session = var("CLAUDE_CODE_SESSION_ID")?.into_string().ok()?;
    session.parse::<Id>().ok()?;
    Some(Entry {
        pid: std::os::unix::process::parent_id(),
        session,
        cwd: std::env::current_dir().ok()?,
        status: "busy".into(),
        waiting_for: None,
        proc_start: None,
    })
}
/// Set by the listener for a session that it started again. `claude -p` looks hosted, that is why.
pub const WOKEN: &str = "ZACK_WOKEN";
/// Whether another program runs the client above this process and shows its sessions to a person.
pub fn hosted(host: Host) -> bool {
    if var(WOKEN).is_some() {
        return false;
    }
    // T3 Code runs all three clients and says so here.
    if var("T3CODE_THREAD_ID").is_some() {
        return true;
    }
    let has = |args: &[String], what: &str| args.iter().any(|a| a == what);
    match host {
        // `cli` is a terminal. The others are scripts, editors and apps.
        Host::Claude => var("CLAUDE_CODE_ENTRYPOINT").is_some_and(|v| v != "cli"),
        // An app server that is not Codex's own daemon belongs to an editor or an app.
        Host::Codex => hosted_codex(&[std::os::unix::process::parent_id()]),
        // With `--standalone` it is OpenCode itself that talks to its server this way.
        Host::Opencode => {
            let above = ancestors();
            let is = |n: usize, what| above.get(n).is_some_and(|pid| has(&arguments(*pid), what));
            is(0, "--stdio") && !is(1, "--standalone")
        }
    }
}

/// A process and when it began, because numbers are used again.
fn server(pid: u32) -> Option<String> {
    let began = match cfg!(target_os = "linux") {
        true => stat(pid)?.get(19)?.clone(),
        false => ps(pid, "lstart=")?,
    };
    Some(format!("{pid} {began}"))
}
/// How a command reaches the OpenCode server that started this process. Its own background service
/// needs no address. `None` if the server does not say where it listens.
pub fn opencode_server() -> Option<Vec<String>> {
    address(&arguments(std::os::unix::process::parent_id()))
}
fn address(args: &[String]) -> Option<Vec<String>> {
    if args.iter().any(|a| a == "--service") {
        return Some(vec![]);
    }
    let value = |name: &str| {
        let next = args.iter().skip_while(|a| *a != name).nth(1);
        let joined = || {
            args.iter()
                .find_map(|a| a.strip_prefix(&format!("{name}=")))
        };
        next.map(String::as_str).or_else(joined)
    };
    if !args.iter().any(|a| a == "serve") {
        return None;
    }
    let host = match value("--hostname") {
        None | Some("0.0.0.0" | "::") => "127.0.0.1".into(),
        Some(host) if host.contains(':') => format!("[{host}]"),
        Some(host) => host.to_owned(),
    };
    // Without one it takes this. If it had to move, the wrong server refuses the password or the id.
    let port: u16 = value("--port").unwrap_or("4096").parse().ok()?;
    (port != 0).then(|| vec!["--server".into(), format!("http://{host}:{port}")])
}

/// The session that made this call, for the clients that say so.
pub fn from_meta(host: Host, meta: &Value) -> Option<Seat> {
    let session = match host {
        Host::Claude => return None,
        Host::Codex => meta["threadId"]
            .as_str()
            .or_else(|| meta["x-codex-turn-metadata"]["thread_id"].as_str()),
        Host::Opencode => meta["ai.opencode/sessionID"].as_str(),
    }?;
    // It becomes an argument of a command and part of a file name.
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if session.is_empty() || session.len() > 100 || !session.chars().all(plain) {
        return None;
    }
    if session.starts_with('-') {
        return None;
    }
    let above = std::os::unix::process::parent_id();
    Some(Seat {
        host,
        session: session.into(),
        dir: std::env::current_dir().ok()?,
        config: host.config_var().and_then(|name| {
            // Codex does not hand its variables on.
            var(name).or_else(|| variable(above, name)).map(Into::into)
        }),
        path: var("PATH").and_then(|p| p.into_string().ok()),
        hosted: hosted(host),
        machine: machine().into(),
        server: (host == Host::Opencode).then(|| server(above)).flatten(),
    })
}
/// The session whose shell runs this process, if an agent and not a person does.
pub fn of_shell() -> Option<Seat> {
    if let Some(thread) = var("CODEX_THREAD_ID").and_then(|t| t.into_string().ok()) {
        let mut seat = from_meta(Host::Codex, &serde_json::json!({"threadId":thread}))?;
        // The program above is a shell. What runs the thread is not known from here.
        seat.hosted = hosted_codex(&ancestors());
        return Some(seat);
    }
    // Claude Code sets it for every command it runs, so a person's own shell costs nothing.
    var("CLAUDECODE")?;
    claude_now(true).map(|(seat, _)| seat)
}
fn hosted_codex(above: &[u32]) -> bool {
    above.iter().any(|pid| {
        let args = arguments(*pid);
        let has = |what: &str| args.iter().any(|a| a == what);
        has("app-server") && !has("--managed-daemon")
    })
}
fn arguments(pid: u32) -> Vec<String> {
    match fs::read(format!("/proc/{pid}/cmdline")) {
        Ok(bytes) => bytes
            .split(|b| *b == 0)
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect(),
        Err(_) => ps(pid, "args=")
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
    }
}
/// A variable of another process of this user. macOS does not show them, so there it is unknown
/// and the default folder has to prove itself by holding the session.
fn variable(pid: u32, name: &str) -> Option<OsString> {
    use std::os::unix::ffi::OsStringExt;
    let bytes = fs::read(format!("/proc/{pid}/environ")).ok()?;
    let start = format!("{name}=");
    bytes
        .split(|b| *b == 0)
        .find_map(|v| v.strip_prefix(start.as_bytes()))
        .filter(|v| !v.is_empty())
        .map(|v| OsString::from_vec(v.to_vec()))
}

/// Whether Codex's own background process answers for this folder.
pub fn codex_daemon(config: &Path) -> bool {
    let socket = config.join("app-server-control/app-server-control.sock");
    std::os::unix::net::UnixStream::connect(socket).is_ok()
}
/// The client's command, in the folders where the session found it.
pub fn program(seat: &Seat) -> Option<PathBuf> {
    let own = seat.path.clone().map(OsString::from);
    [own, var("PATH")].into_iter().flatten().find_map(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(seat.host.command()))
            .find(|file| file.is_absolute() && file.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_of_an_opencode_server_is_in_its_command() {
        let of = |line: &str| {
            let args: Vec<String> = line.split(' ').map(String::from).collect();
            address(&args).map(|a| a.join(" "))
        };
        let at = |url: &str| Some(format!("--server http://{url}"));
        assert_eq!(of("opencode serve --port 5000"), at("127.0.0.1:5000"));
        assert_eq!(
            of("opencode serve --hostname=0.0.0.0"),
            at("127.0.0.1:4096")
        );
        assert_eq!(of("opencode serve --hostname ::1 --port=7"), at("[::1]:7"));
        assert_eq!(of("opencode serve --service"), Some(String::new()));
        // It took a free one and tells only the program that started it.
        assert_eq!(of("opencode serve --stdio --port 0"), None);
        assert_eq!(of("sh -c something"), None);
    }
}
