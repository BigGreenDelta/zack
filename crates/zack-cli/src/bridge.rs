//! The half of the wake-up that lives in `zack mcp`, next to the agent.
//!
//! It knows which session is open here, notes what that session asks, and keeps one line to the
//! listener. The line is open as long as the client runs. The key to Claude's inbox stays in this
//! process: the listener sends the text, and this process puts it in.
use crate::{
    asks::{self, Asks, Noted, Read, Sending},
    client::{Client, backoff},
    course::{
        Seen,
        opencode::{Server, Told},
    },
    daemon,
    error::{Error, Result},
    os,
    seat::{self, Host, Seat},
    terms::{self, Terms},
    wake,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use zack_proto::{Id, Presence};

/// How often this looks at the client's own record of the session, which is one small file.
const LOOK: Duration = Duration::from_secs(5);
/// Unchanged facts are repeated this often.
const REPEAT: Duration = Duration::from_secs(30);
/// A session that does not say what it does counts as working this long after a call.
const FRESH: Duration = Duration::from_secs(90);
/// A session of a client with many of them is forgotten after this long without a call.
const FORGET: Duration = Duration::from_secs(12 * 3600);

/// A session that is open in some client on this machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Open {
    pub seat: Seat,
    pub state: Presence,
    /// What the client itself is asking in its window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<Prompt>,
    /// What it does, of a client that keeps no record for the listener to read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
    /// Somebody opened it here, and the listener has not said yet that it noted that.
    #[serde(default)]
    pub new: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prompt {
    Permission,
    Question,
}
/// What became of a text for an open session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Posted {
    Done,
    /// This client shows another session now.
    Gone,
    /// It did not arrive.
    Failed,
    Unknown,
}

/// A seat for the line to the listener. Codex is told something through its own command, so for that
/// one the listener needs to know how it runs.
fn slim(seat: Seat) -> Seat {
    match seat.host {
        Host::Codex => seat,
        _ => Seat {
            path: None,
            terms: None,
            ..seat
        },
    }
}
fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Bridge {
    host: Host,
    client: Arc<Client>,
    asks: Asks,
    socket: PathBuf,
    /// Sessions that made a call here, for clients that name them.
    seen: Mutex<HashMap<String, (Seat, Instant)>>,
    /// The OpenCode server that started this process, and what it said about these sessions.
    server: OnceLock<Option<Server>>,
    said: Mutex<HashMap<String, Told>>,
    /// Wake-ups this process has already put into the inbox.
    posted: Mutex<HashSet<Id>>,
    /// Sessions of which the listener said that it noted that they are open here.
    told: Mutex<HashSet<String>>,
    connected: AtomicBool,
    started: AtomicBool,
    /// How the client above this process was started: where it finds commands, and its rules.
    start: tokio::sync::OnceCell<(Option<String>, Option<Terms>)>,
    /// Something changed that the listener should hear at once.
    news: tokio::sync::Notify,
}

impl Bridge {
    pub fn new(host: Host, client: Arc<Client>) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            host,
            asks: Asks::open(client.store(), client.id())?,
            socket: client.store().socket(client.id()),
            client,
            seen: Default::default(),
            server: Default::default(),
            said: Default::default(),
            posted: Default::default(),
            told: Default::default(),
            connected: Default::default(),
            started: Default::default(),
            start: Default::default(),
            news: Default::default(),
        }))
    }

    async fn seat(self: &Arc<Self>, meta: &Value) -> Option<Seat> {
        if self.host != Host::Claude {
            let seat = seat::from_meta(self.host, meta)?;
            let now = Instant::now();
            let mut seen = held(&self.seen);
            let old = seen.remove(&seat.session);
            let mut noted = seat.clone();
            if self.host == Host::Codex {
                // Only this process stands below Codex and can read under which rules it runs.
                noted.terms = old.as_ref().and_then(|(seat, _)| seat.terms.clone());
                if noted.terms.is_none() {
                    noted.learn_terms();
                }
            }
            seen.insert(seat.session.clone(), (noted, now));
            if old.is_none_or(|(_, at)| at.elapsed() > FRESH) {
                self.news.notify_one();
            }
            return Some(seat);
        }
        claude(true).await.map(|(seat, _)| seat)
    }
    /// Called with the writes of one call before they are sent.
    pub async fn before(self: &Arc<Self>, meta: &Value, writes: &[(&str, &Value)]) -> Noted {
        // Reads look for the session themselves, and only if they find an answer.
        let matters = |(op, _): &(&str, &Value)| {
            asks::concerns(op) && !matches!(*op, "prime" | "request.list" | "request.wait")
        };
        // Codex and OpenCode name themselves in every call, and that is all we ever learn of them.
        let seat = match self.host != Host::Claude || writes.iter().any(matters) {
            true => self.seat(meta).await,
            false => None,
        };
        let noted = self.asks.sending(seat, writes);
        if !noted.begun.is_empty() && !self.connected.load(Ordering::Relaxed) {
            self.start_listener();
        }
        noted
    }
    /// Called with operation, input and reply, see `Asks::after`.
    pub async fn after(
        self: &Arc<Self>,
        meta: &Value,
        noted: Noted,
        refused: bool,
        replies: &[(&str, &Value, &Value)],
    ) -> (Option<Read>, bool) {
        if !noted.begun.is_empty() {
            self.news.notify_one();
        }
        self.asks
            .after(noted, refused, replies, self.seat(meta))
            .await
    }
    /// What waits for this session, for `prime`.
    pub async fn own_lines(self: &Arc<Self>, meta: &Value, brief: &mut Value) {
        let seat = self.seat(meta).await;
        let seat = seat.as_ref();
        self.asks.own_lines(&self.client, seat, brief).await;
    }
    /// See `Asks::waiting_for`.
    pub async fn waiting(self: &Arc<Self>, meta: &Value) -> Result<Value> {
        let seat = self.seat(meta).await;
        let seat = seat.ok_or_else(|| Error::invalid("Zack does not know this session."))?;
        self.asks.waiting_for(&self.client, &seat).await
    }
    /// Called right before the reply is written out.
    pub fn sending(&self, params: &Value, reads: Vec<Read>) -> Result<Vec<Sending>> {
        let mut sent = vec![];
        for read in reads {
            match self.asks.reply(read, seat::call(self.host, params)) {
                Ok(one) => sent.push(one),
                Err(e) => {
                    sent.into_iter().for_each(Sending::failed);
                    return Err(e);
                }
            }
        }
        Ok(sent)
    }
    /// Called at once when it is out.
    pub async fn read(&self, sent: Vec<Sending>) {
        sent.iter().for_each(Sending::arrived);
        for sent in sent {
            sent.report(&self.client).await;
        }
    }
    /// A listener that ran here once and is gone would leave the answer lying. Tried once.
    fn start_listener(&self) {
        let (store, id) = (self.client.store().clone(), self.client.id().to_owned());
        let ran = store
            .profile_dir(&id)
            .is_ok_and(|dir| dir.entry("daemon.lock").is_ok());
        if !ran || self.started.swap(true, Ordering::Relaxed) {
            return;
        }
        tokio::spawn(async move {
            let started = match std::env::current_exe() {
                Ok(exe) => daemon::start_detached(&store, &id, &exe, None)
                    .await
                    .map(drop),
                Err(e) => Err(Error::invalid(e.to_string())),
            };
            if let Err(e) = started {
                eprintln!("{e}");
            }
        });
    }

    /// What the listener needs to know of a session to find it. The rest is in the question itself,
    /// and a line has a limit.
    fn entry(&self, seat: Seat, state: Presence, prompt: Option<Prompt>) -> Open {
        let new = !held(&self.told).contains(&seat.session);
        Open {
            seat: slim(seat),
            state,
            prompt,
            seen: None,
            new,
        }
    }
    /// Asks OpenCode what its sessions do. One that rests is not asked again, and without an answer
    /// the last one holds: when the server ends, so does this process.
    async fn ask_server(&self) {
        let seats: Vec<Seat> = {
            let seen = held(&self.seen);
            seen.values().map(|(seat, _)| seat.clone()).collect()
        };
        let server = self.server.get_or_init(Server::above);
        let Some(server) = server.as_ref().filter(|_| !seats.is_empty()) else {
            return;
        };
        let Some(active) = server.active().await else {
            return;
        };
        for seat in seats {
            let works = active.contains(&seat.session);
            let before = held(&self.said).get(&seat.session).cloned();
            if !works && before.as_ref().is_some_and(|b| b.seen.works == Some(false)) {
                continue;
            }
            let told = server.look(&seat, works, before.unwrap_or_default()).await;
            if let Some(told) = told {
                held(&self.said).insert(seat.session, told);
            }
        }
    }
    async fn open(&self) -> Vec<Open> {
        if self.host == Host::Claude {
            let Some((seat, entry)) = claude(false).await else {
                return vec![];
            };
            let prompt = match entry.waiting_for.as_deref() {
                Some("permission prompt" | "sandbox request") => Some(Prompt::Permission),
                Some("input needed") => Some(Prompt::Question),
                _ => None,
            };
            let state = entry.presence();
            let prompt = prompt.filter(|_| state == Presence::WaitingForHuman);
            return vec![self.entry(seat, state, prompt)];
        }
        if self.host == Host::Opencode {
            self.ask_server().await;
        }
        let mut seen = held(&self.seen);
        seen.retain(|_, (_, at)| at.elapsed() < FORGET);
        let mut said = held(&self.said);
        said.retain(|session, _| seen.contains_key(session));
        // Whoever comes back after that is new again.
        held(&self.told).retain(|session| seen.contains_key(session));
        let mut seen: Vec<&(Seat, Instant)> = seen.values().collect();
        seen.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        let mut room = daemon::MAX_IPC as usize - 1024;
        let open = seen.into_iter().map(|(seat, at)| {
            let said = said.get(&seat.session);
            let prompt = said.and_then(|told| told.prompt);
            let works = said.and_then(|told| told.seen.works);
            let state = match works.unwrap_or(at.elapsed() < FRESH) {
                _ if prompt.is_some() => Presence::WaitingForHuman,
                true => Presence::Working,
                false => Presence::Idle,
            };
            let seen = said.map(|told| told.seen.clone());
            Open {
                seen,
                ..self.entry(seat.clone(), state, prompt)
            }
        });
        // One server can hold very many. The ones that did something last count.
        let mut open: Vec<Open> = open
            .take_while(|open| {
                let size = json!(open).to_string().len() + 1;
                let fits = size <= room;
                room = room.saturating_sub(size);
                fits
            })
            .collect();
        open.sort_by(|a, b| a.seat.session.cmp(&b.seat.session));
        open
    }
    /// The line about these sessions. They are all in one client, so the first one says for all how
    /// that was started. When the window is closed, nobody can read it any more.
    async fn attach(&self, open: &[Open]) -> String {
        let line = |open: &[Open]| format!("{}\n", json!({"type":"attach","open":open}));
        let mut told = open.to_vec();
        if let Some(first) = told.first_mut().filter(|first| !first.seat.hosted) {
            let mut seat = first.seat.clone();
            let learn = move || {
                seat.learn_terms();
                let path = std::env::var("PATH").ok();
                (path, seat.terms)
            };
            let start = self.start.get_or_init(async || {
                let learned = tokio::task::spawn_blocking(learn).await;
                learned.unwrap_or_default()
            });
            (first.seat.path, first.seat.terms) = start.await.clone();
        }
        let whole = line(&told);
        match whole.len() < daemon::MAX_IPC as usize {
            true => whole,
            false => line(open),
        }
    }
    /// Keeps the line to the listener until the client ends this process.
    pub async fn run(self: Arc<Self>) {
        let mut attempt = 0;
        loop {
            let line = self.line(&mut attempt).await;
            self.connected.store(false, Ordering::Relaxed);
            if line.is_err() {
                attempt += 1;
            }
            tokio::time::sleep(Duration::from_secs(1) + backoff(attempt)).await;
        }
    }
    async fn line(&self, attempt: &mut u32) -> std::io::Result<()> {
        let stream = os::connect(&self.socket).await?;
        if !os::same_user(&stream) {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        *attempt = 0;
        self.connected.store(true, Ordering::Relaxed);
        let (read, mut write) = stream.into_split();
        let mut read = BufReader::new(read);
        let mut told: Option<(Vec<Open>, Instant)> = None;
        let mut line = vec![];
        loop {
            let open = self.open().await;
            let known = told
                .as_ref()
                .is_some_and(|(old, at)| *old == open && at.elapsed() < REPEAT);
            if !known {
                let news = self.attach(&open).await;
                write.write_all(news.as_bytes()).await?;
                if self.host == Host::Claude && !open.is_empty() {
                    // The window shows one session. An earlier one is opened again when it returns.
                    let shows = |session: &String| open.iter().any(|o| o.seat.session == *session);
                    held(&self.told).retain(shows);
                }
                told = Some((open, Instant::now()));
            }
            // `read_until` keeps what it has in `line`, so nothing is lost when time runs out.
            let mut limited = (&mut read).take(daemon::MAX_IPC);
            let read = tokio::select! {
                read = limited.read_until(b'\n', &mut line) => read?,
                () = tokio::time::sleep(LOOK) => continue,
                () = self.news.notified() => continue,
            };
            if read == 0 || line.last() != Some(&b'\n') {
                return Ok(());
            }
            let message: Value = serde_json::from_slice(&line).unwrap_or_default();
            line.clear();
            if message["type"] == "post" {
                let result = self.post(&message).await;
                let reply = json!({"type":"posted","wake":message["wake"],"result":result});
                write.write_all(format!("{reply}\n").as_bytes()).await?;
            } else if message["type"] == "welcomed"
                && let Some(session) = message["session"].as_str()
            {
                held(&self.told).insert(session.to_owned());
            }
        }
    }
    /// Puts one line into the inbox of the session, at most once for each wake-up.
    async fn post(&self, message: &Value) -> Posted {
        let wake = message["wake"].as_str().and_then(|id| id.parse().ok());
        let (Some(wake), Some(text)) = (wake, message["text"].as_str()) else {
            return Posted::Failed;
        };
        if held(&self.posted).contains(&wake) {
            return Posted::Done;
        }
        if self.host == Host::Opencode {
            return self.pass(message, wake, text).await;
        }
        // The inbox belongs to the window, and the window can show another session by now.
        match claude(true).await {
            Some((seat, _)) if message["session"] == seat.session.as_str() => {}
            _ => return Posted::Gone,
        }
        let result = async {
            let inbox = inbox().await.map_err(|e| (Posted::Failed, e))?;
            held(&self.posted).insert(wake);
            put(inbox, text).await.map_err(|e| (Posted::Unknown, e))
        };
        match result.await {
            Ok(()) => Posted::Done,
            Err((result, e)) => {
                eprintln!("Zack cannot reach the inbox of this session: {e}");
                result
            }
        }
    }
    /// OpenCode's server started this process, so its address and its password are here. The same
    /// id arrives only once, however often it is sent.
    async fn pass(&self, message: &Value, wake: Id, text: &str) -> Posted {
        let session = message["session"].as_str().unwrap_or_default();
        let seat = held(&self.seen).get(session).map(|(seat, _)| seat.clone());
        let Some(seat) = seat else {
            return Posted::Gone;
        };
        let sent = async {
            let server = seat::opencode_server()
                .ok_or_else(|| Error::invalid("the address of its server is not known"))?;
            let mut command = terms::client_command(&seat)?;
            // The key of the very server that this command talks to. Nothing else gets it.
            for name in [
                "OPENCODE_PASSWORD",
                "OPENCODE_SERVER_PASSWORD",
                "OPENCODE_SERVER_USERNAME",
            ] {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
            command.args(server).args(wake::message(&seat, wake, text));
            wake::finish(&seat, command).await
        };
        match sent.await {
            Ok(result) => {
                if result == Posted::Done {
                    held(&self.posted).insert(wake);
                }
                result
            }
            Err(e) => {
                eprintln!("Zack cannot reach this session: {e}");
                Posted::Failed
            }
        }
    }
}
async fn claude(thorough: bool) -> Option<(Seat, seat::Entry)> {
    tokio::task::spawn_blocking(move || seat::claude_now(thorough))
        .await
        .ok()?
}
/// Claude Code hands the address and the key of its inbox only to its own children.
async fn inbox() -> std::io::Result<os::Line> {
    let socket = std::env::var("CLAUDE_CODE_MESSAGING_SOCKET");
    let inbox = os::connect(socket.map_err(|_| std::io::ErrorKind::NotFound)?.as_ref()).await?;
    match os::same_user(&inbox) {
        true => Ok(inbox),
        false => Err(std::io::ErrorKind::PermissionDenied.into()),
    }
}
async fn put(mut stream: os::Line, text: &str) -> std::io::Result<()> {
    let mut lines = zeroize::Zeroizing::new(String::with_capacity(1024));
    if let Ok(token) = std::env::var("CLAUDE_CODE_MESSAGING_TOKEN") {
        let token = zeroize::Zeroizing::new(token);
        // No copy of it stays behind. What it is made of needs no quoting in JSON.
        if token
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '\\'))
        {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        for part in [r#"{"type":"auth","token":""#, &token, "\"}\n"] {
            lines.push_str(part);
        }
    }
    let message = json!({"type":"user","message":{"role":"user","content":text}});
    lines.push_str(&format!("{message}\n"));
    stream.write_all(lines.as_bytes()).await?;
    os::finish(stream).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listener_knows_how_codex_runs() {
        let mut seat = Seat::claude("a1".into(), "/".into(), None, Some("/bin".into()));
        seat.host = Host::Codex;
        seat.learn_terms();
        let known = slim(seat.clone());
        assert!(known.terms.is_some() && known.path.is_some());
        seat.host = Host::Claude;
        let known = slim(seat);
        assert!(known.terms.is_none() && known.path.is_none());
    }
}
