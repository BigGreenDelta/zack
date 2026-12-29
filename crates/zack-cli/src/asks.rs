//! Which session asked what. One private file per request, written before the request is sent, so
//! an answer finds its way back even if everything on this machine died in between.
use crate::{
    client::{Client, Reply},
    dir::Dir,
    door::own,
    error::{Error, Result},
    profile::Store,
    seat::{self, Host, Seat},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{Read as _, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};
use zack_proto::{ErrorCode, Id, NotStarted, Time};

const ASKS: &str = "asks";
/// Of the files here and of those in `wakes`. A file with another one is left as it is, and wakes
/// nobody.
pub const VERSION: u32 = 1;
/// An answer that the agent has read, until the server knows it too.
const READ: &str = ".read";
/// The same before the reply is out. Between the two the process that writes it can end.
const SENT: &str = ".sent";
/// This request is over for good. Whoever sends it again gets the old reply from the server and
/// would look like somebody who waits. The server keeps those replies for ever, so this stays too.
const DONE: &str = ".done";
/// The issue that a session has at work, under the id of the session.
const ON: &str = ".on";
/// The server takes this many receipts in one report.
pub const REPORT: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Waits for the result.
    Asked,
    /// Took over work and waits until a person releases it.
    Claimed,
    /// The listener's own question whether a session may go on.
    Guard,
    /// Not a request but an issue that this session took on. Nobody who comes next can read where
    /// it stands. The id is that of the issue.
    Stand,
    /// The listener's note that the client asks something in its own window.
    Window,
}
impl Role {
    /// Whether a session goes on with the answer.
    pub fn waits(self) -> bool {
        matches!(self, Self::Asked | Self::Claimed)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub at: Time,
    /// A person decided, and not another agent or the clock.
    pub person: bool,
    /// The owner let a paused session go on.
    #[serde(default)]
    pub go_on: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub version: u32,
    pub request: Id,
    pub role: Role,
    pub seat: Seat,
    pub at: Time,
    /// A person has to answer, not another agent.
    pub person: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered: Option<Answered>,
    /// The session has the news. It has not read the answer yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub woken: Option<Time>,
    #[serde(default)]
    pub left: Left,
    /// The server has it. Without that it may never have got there. Of an issue: nobody has to write
    /// its Stand any more.
    #[serde(default)]
    pub known: bool,
    /// The Stand of an issue is written, since the last time that somebody asked for one.
    #[serde(default)]
    pub stand: bool,
    /// Of an issue that never began here: nothing of it is in the folder.
    #[serde(default)]
    pub bare: bool,
    /// A person gave the issue to another agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves: Option<Leaves>,
    /// Of a card about a limit: the answer that lets the session go on, and from when on it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub go: Option<(String, Time)>,
    /// How often the session got the news and could not read it, because its account was at a limit.
    #[serde(default)]
    pub rested: u32,
    /// The process that brings the answer into the client's window, see `window` and `seat::born`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook: Option<String>,
    /// Of an issue: what of the session is about it. Without it nobody can tell, and nothing goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
}
/// Which words of a session are about its issue.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    /// Where the record of the client ended when the session took the issue on. `None`: the session
    /// was started for this issue alone.
    pub record: Option<Place>,
    /// The version of the issue that this made. The same call once more gets the same one back.
    #[serde(default)]
    pub rev: Option<String>,
    pub from: Option<Time>,
    /// From here on the session has another issue as well.
    pub until: Option<Time>,
}
impl Span {
    /// From this moment on. OpenCode has no record with an end, so there it is `None`.
    fn here(seat: &Seat, rev: Option<&str>) -> Option<Self> {
        Some(Self {
            record: Some(Place::end(seat.record()?)?),
            rev: rev.map(Into::into),
            from: Some(crate::now()),
            until: None,
        })
    }
}
/// The start of a line in a record that only grows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub file: PathBuf,
    pub at: u64,
    /// What stands right before it, as a digest. In a file that was written anew it is something else.
    before: Id,
}
impl Place {
    /// Behind the last whole line.
    pub fn end(file: PathBuf) -> Option<Self> {
        let length = std::fs::metadata(&file).ok()?.len();
        let tail = Self::tail(&file, length, 64 << 10)?;
        let at = match tail.iter().rposition(|b| *b == b'\n') {
            Some(n) => length - (tail.len() - n - 1) as u64,
            None if tail.len() as u64 == length => 0,
            None => return None,
        };
        let before = Self::digest(&file, at)?;
        Some(Self { file, at, before })
    }
    /// Whether this is still the same place in the same file.
    pub fn is_in(&self, file: &Path) -> bool {
        self.file == file && Self::digest(file, self.at) == Some(self.before)
    }
    fn digest(file: &Path, at: u64) -> Option<Id> {
        let tail = Self::tail(file, at, 1 << 10)?;
        Some(seat::digest(&String::from_utf8_lossy(&tail)))
    }
    /// The last bytes before `at`, `None` if the file is shorter.
    fn tail(file: &Path, at: u64, most: u64) -> Option<Vec<u8>> {
        let mut file = std::fs::File::open(file).ok()?;
        let mut tail = vec![0; at.min(most) as usize];
        file.seek(SeekFrom::Start(at - tail.len() as u64)).ok()?;
        file.read_exact(&mut tail).ok()?;
        Some(tail)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaves {
    pub since: Time,
    /// That one is at it already.
    pub gone: bool,
    /// The session was told, or cannot be.
    pub told: bool,
    /// What goes over. From here on nothing in the folder counts any more, also after a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<Out>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Out {
    /// All its files, or its notes only.
    pub commit: Option<String>,
    pub noted: bool,
    /// Where the commit is on the remote.
    pub branch: Option<String>,
    /// What stays here, for the person.
    pub words: Option<String>,
}
impl Ask {
    /// The session can still get the news. An answer that is dated later waits for that time.
    pub fn ready(&self) -> bool {
        let here = matches!(self.left, Left::No | Left::Open);
        let now = self.answered.is_some_and(|a| a.at <= crate::now());
        self.role.waits() && now && self.woken.is_none() && here
    }
}
/// Who still brings the answer to the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Left {
    #[default]
    No,
    /// Nobody here, until a person opens the session.
    Closed,
    /// It was opened since, so the answer may go into its window. It is still not started for it.
    Open,
    /// Its thread may have the answer already, and nobody can say. It is never sent again, also not
    /// once a person opens the thread.
    Unsure,
}

/// For the card of the person who answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub request: Id,
    pub state: What,
    pub at: Time,
    pub client: Host,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<NotStarted>,
    /// The agent has read the fallback. Nobody had answered by then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fallback: bool,
}
impl Receipt {
    pub fn new(request: Id, state: What, seat: &Seat) -> Self {
        Self {
            request,
            state,
            at: crate::now(),
            client: seat.host,
            session: seat::short_name(seat.host, &seat.session),
            why: None,
            fallback: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Delivered,
    Resumed,
    OpenSession,
    /// The agent has read it.
    Working,
}

/// What one reply tells a session. It counts from the moment in which the reply is written out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Read {
    pub seat: Seat,
    pub receipts: Vec<Receipt>,
    /// Decided at once in the reply to the question itself. No card waits for a word about it.
    #[serde(default)]
    also: Vec<Id>,
    #[serde(default)]
    pub at: Option<Time>,
    /// How the client's own record names the call that this answers, see `seat::call`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// The process that writes the reply, see `seat::born`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer: Option<String>,
}
impl Read {
    pub fn requests(&self) -> impl Iterator<Item = Id> + '_ {
        let ids = self.receipts.iter().map(|r| r.request);
        ids.chain(self.also.iter().copied())
    }
    pub fn age(&self) -> Duration {
        let age = self.at.and_then(|at| (crate::now() - at).to_std().ok());
        age.unwrap_or(Duration::MAX)
    }
}
/// A reply with an answer in it, on its way to the client. If it is dropped in the middle, the note
/// stays, because nobody here knows then.
#[must_use]
pub struct Sending {
    asks: Asks,
    name: Option<String>,
    read: Read,
}
impl Sending {
    /// It could not be written out.
    pub fn failed(self) {
        if let Some(name) = &self.name {
            self.asks.unsent(name);
        }
    }
    /// It is out, so nobody has to wake the session for it. Nothing slow may come before this.
    pub fn arrived(&self) {
        if let Some(name) = &self.name {
            let _ = self.asks.arrived(name);
        }
    }
    /// The rest, after `arrived`. If this process does not come to it, the listener does.
    pub async fn report(mut self, client: &Client) {
        for id in self.read.requests() {
            self.asks.done(id);
        }
        let session = self.read.seat.id();
        let on = self.asks.on(session);
        let receipts = &mut self.read.receipts;
        match report(client, session, on, "working", true, receipts).await {
            // The listener says the rest later.
            Ok(()) if !self.read.receipts.is_empty() => {}
            Ok(()) => {
                if let Some(name) = self.name {
                    let _ = own::remove(&self.asks.0, format!("{name}{READ}"));
                }
            }
            Err(e) => eprintln!("Zack cannot report that the work goes on: {e}"),
        }
    }
}
/// A file that this version cannot read, and what it still says.
pub struct Strange {
    pub request: Id,
    pub host: Option<Host>,
    /// The client's own id of it.
    pub session: Option<String>,
}

/// The files of one profile.
#[derive(Clone)]
pub struct Asks(Dir);
impl Asks {
    pub fn open(store: &Store, profile: &str) -> Result<Self> {
        let dir = store.profile_dir(profile)?.private_child(ASKS)?;
        Ok(Self(dir))
    }
    fn name(request: Id) -> String {
        format!("{request}.json")
    }
    fn holds(&self, name: &str) -> Result<bool> {
        match self.0.entry(name) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(Error::invalid(format!("{ASKS}/{name}: {e}"))),
        }
    }
    /// The first session that asks waits. Whoever repeats its question changes nothing, not even
    /// after the answer.
    pub fn begin(&self, request: Id, role: Role, person: bool, mut seat: Seat) -> Result<bool> {
        if self.holds(&Self::name(request))? || self.holds(&format!("{request}{DONE}"))? {
            return Ok(false);
        }
        if (role.waits() || role == Role::Stand) && seat.terms.is_none() {
            seat.learn_terms();
        }
        self.save(&Ask {
            version: VERSION,
            request,
            role,
            seat,
            at: crate::now(),
            person,
            answered: None,
            woken: None,
            left: Left::No,
            known: false,
            stand: false,
            bare: false,
            leaves: None,
            go: None,
            rested: 0,
            hook: None,
            span: None,
        })?;
        Ok(true)
    }
    fn save(&self, ask: &Ask) -> Result<()> {
        let bytes = serde_json::to_vec(ask).map_err(|_| Error::invalid("ask"))?;
        own::write(&self.0, &Self::name(ask.request), &bytes)?;
        // Another process can have read the answer in this moment.
        if self.holds(&format!("{}{DONE}", ask.request))? {
            self.forget(ask.request);
        }
        Ok(())
    }
    /// Changes what is on the disk now, if it is still there.
    pub fn change(&self, request: Id, change: impl FnOnce(&mut Ask)) -> Result<()> {
        let Some(old) = self.get(request)? else {
            return Ok(());
        };
        let mut new = old.clone();
        change(&mut new);
        if new == old {
            return Ok(());
        }
        self.save(&new)
    }
    fn read_file(&self, request: Id) -> Result<Option<Result<Ask, Strange>>> {
        let bytes = match self.0.read_private(Self::name(request)) {
            Ok(bytes) => bytes,
            Err(e) if e.is_not_found() => return Ok(None),
            Err(e) => return Err(e),
        };
        let value: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let machine = value["seat"]["machine"].as_str();
        // People keep their settings in synced folders. One from another computer is not ours.
        if machine.is_some_and(|m| m != seat::machine()) {
            return Ok(None);
        }
        let known = value["version"] == VERSION;
        let ask = known.then(|| serde_json::from_value(value.clone()).ok());
        Ok(Some(ask.flatten().ok_or_else(|| {
            let host = serde_json::from_value(value["seat"]["host"].clone()).ok();
            let session = value["seat"]["session"].as_str();
            Strange {
                request,
                host,
                session: session.map(str::to_owned),
            }
        })))
    }
    pub fn get(&self, request: Id) -> Result<Option<Ask>> {
        Ok(self.read_file(request)?.and_then(Result::ok))
    }
    /// It is over, and it stays over when somebody asks the same again.
    pub fn done(&self, request: Id) {
        // On a full disk this fails and the next line does not. The answer was read all the same.
        let _ = own::write(&self.0, &format!("{request}{DONE}"), b"");
        self.forget(request);
    }
    /// It never got to the server, or it is about something that can come again.
    pub fn forget(&self, request: Id) {
        let _ = own::remove(&self.0, Self::name(request));
    }
    fn files(&self) -> Result<Vec<Result<Ask, Strange>>> {
        let names = self.0.names()?;
        let ids = |end: &str| -> Vec<Id> {
            let names = names.iter().filter_map(|n| n.to_str()?.strip_suffix(end));
            names.filter_map(|id| id.parse().ok()).collect()
        };
        let over: HashSet<Id> = ids(DONE).into_iter().collect();
        let mut files = vec![];
        for id in ids(".json") {
            // Whoever read it was stopped between the two files.
            if over.contains(&id) {
                self.forget(id);
                continue;
            }
            files.extend(self.read_file(id)?);
        }
        Ok(files)
    }
    pub fn list(&self) -> Result<Vec<Ask>> {
        let mut asks: Vec<Ask> = self.files()?.into_iter().filter_map(Result::ok).collect();
        asks.sort_by_key(|a| (a.at, a.request));
        Ok(asks)
    }
    pub fn strange(&self) -> Result<Vec<Strange>> {
        let files = self.files()?.into_iter();
        Ok(files.filter_map(Result::err).collect())
    }
}

/// Operations that can make a session wait or end its waiting. None of them carries a secret.
pub fn concerns(op: &str) -> bool {
    const OPS: &[&str] = &[
        "prime",
        "request.ask",
        "request.handoff",
        "request.claim",
        "request.list",
        "request.wait",
        "key.request",
        "issue.transition",
        "issue.update",
    ];
    OPS.contains(&op)
}
/// What one call has to do with waiting.
#[derive(Default)]
pub struct Noted {
    pub seat: Option<Seat>,
    pub begun: Vec<Id>,
    /// Somebody waits for an answer, and it is not on the disk who.
    lost: bool,
}
/// What the calls of a session mean for it.
impl Asks {
    /// Before the writes are sent.
    pub fn sending(&self, seat: Option<Seat>, writes: &[(&str, &Value)]) -> Noted {
        let mut noted = Noted::default();
        for (op, input) in writes {
            let Some((id, role)) = waits_for(op, input) else {
                continue;
            };
            let person = *op != "request.handoff";
            let begun = seat.clone().map(|s| self.begin(id, role, person, s));
            match begun {
                Some(Ok(true)) => noted.begun.push(id),
                Some(Ok(false)) => {}
                // The question is still asked, and `say_lost` says what to do.
                Some(Err(e)) => {
                    eprintln!("Zack cannot note who asked: {e}");
                    noted.lost = true;
                }
                None => noted.lost = true,
            }
        }
        Noted { seat, ..noted }
    }
    /// After the replies. `refused` means that the server took none of the writes. Returns what the
    /// session learns from them, and whether nobody can wake it for what it asked. `who` is asked
    /// only if there is an answer and the session is not known yet.
    pub async fn after(
        &self,
        mut noted: Noted,
        refused: bool,
        replies: &[(&str, &Value, &Value)],
        who: impl Future<Output = Option<Seat>>,
    ) -> (Option<Read>, bool) {
        if refused {
            for id in noted.begun {
                self.forget(id);
            }
            return (None, false);
        }
        let decided = self.sent(&mut noted, replies);
        let answers = replies
            .iter()
            .flat_map(|(op, _, data)| self.answers(op, data));
        let answers: Vec<(Ask, bool)> = answers.collect();
        if noted.seat.is_none() && !answers.is_empty() {
            noted.seat = who.await;
        }
        let read = noted.seat.and_then(|s| reading(s, answers, decided));
        (read, noted.lost)
    }
    /// Returns what is decided at once, for example that work needs no release.
    fn sent(&self, noted: &mut Noted, replies: &[(&str, &Value, &Value)]) -> Vec<Id> {
        let mut decided = vec![];
        for (op, input, data) in replies {
            let Some(seat) = &noted.seat else {
                noted.lost |= got(op, data).is_some();
                continue;
            };
            if let Some(id) = got(op, data) {
                let begun = self.begin(id, Role::Asked, true, seat.clone());
                noted.lost |= begun.is_err();
            }
            self.stand(seat, op, input, data);
            let id = data["id"].as_str().and_then(|id| id.parse().ok());
            if let (Some(id), Some(state)) = (id, data["state"].as_str())
                && noted.begun.contains(&id)
                && let Ok(Some(ask)) = self.get(id)
            {
                match settled(ask.role, state) {
                    true => decided.push(id),
                    false => drop(self.change(id, |ask| ask.known = true)),
                }
            }
        }
        decided
    }
    /// Work that a session took on needs a Stand before the session ends.
    fn stand(&self, seat: &Seat, op: &str, input: &Value, data: &Value) {
        let Some(issue) = input["id"].as_str().and_then(|id| id.parse().ok()) else {
            return;
        };
        if op == "issue.transition" {
            let takes = input["status"] == "in_progress";
            self.is_on(issue, takes.then(|| seat.id()));
        }
        match op {
            "issue.transition" if input["status"] == "in_progress" => {
                let old = self.get(issue).ok().flatten();
                let alone = |a: &Ask| a.span.as_ref().is_some_and(|s| s.record.is_none());
                let old = old.filter(|a| a.seat.same(seat));
                let rev = data["rev"].as_str();
                // The same call once more changed nothing, so the issue began where it did.
                let again = |a: &Ask| a.span.as_ref().is_some_and(|s| s.rev.as_deref() == rev);
                if rev.is_some() && old.as_ref().is_some_and(again) {
                    return;
                }
                let old = old.filter(alone);
                let span = old.map_or_else(|| Span::here(seat, rev), |a| a.span);
                // Whoever had it before this session has nothing to do with it any more.
                self.forget(issue);
                let _ = self.begin(issue, Role::Stand, false, seat.clone());
                let _ = self.change(issue, |ask| ask.span = span);
                // What is said now is not about what the session had before. A run of Codex does
                // not know the name of its session at first.
                let near = |a: &Ask| alone(a) && a.seat.host == seat.host && a.seat.dir == seat.dir;
                for ask in self.list().unwrap_or_default() {
                    if ask.role == Role::Stand
                        && ask.request != issue
                        && (ask.seat.same(seat) || near(&ask))
                    {
                        let _ = self.change(ask.request, |ask| {
                            if let Some(span) = &mut ask.span {
                                span.until.get_or_insert_with(crate::now);
                            }
                        });
                    }
                }
            }
            "issue.transition" => self.forget(issue),
            "issue.update" if input["patch"]["stand"].is_object() => {
                let _ = self.change(issue, |ask| (ask.known, ask.stand) = (true, true));
            }
            _ => {}
        }
    }
    /// Notes which session has this issue at work, or that none has it any more. Only moving an issue
    /// says that. Whoever comments on another one still works on this. It is only shown to people,
    /// so nothing fails for it.
    pub fn is_on(&self, issue: Id, session: Option<Id>) {
        for (name, other) in self.at_work() {
            if other == Some(issue) {
                let _ = own::remove(&self.0, name);
            }
        }
        if let Some(session) = session {
            let _ = own::write(
                &self.0,
                &format!("{session}{ON}"),
                issue.to_string().as_bytes(),
            );
        }
    }
    /// The issue that this session has at work.
    pub fn on(&self, session: Id) -> Option<Id> {
        let bytes = self.0.read_private(format!("{session}{ON}")).ok()?;
        std::str::from_utf8(&bytes).ok()?.parse().ok()
    }
    fn at_work(&self) -> Vec<(String, Option<Id>)> {
        let names = self.0.names().unwrap_or_default().into_iter();
        let of = |name: std::ffi::OsString| {
            let name = name.into_string().ok()?;
            let session = name.strip_suffix(ON)?.parse().ok()?;
            Some((name, self.on(session)))
        };
        names.filter_map(of).collect()
    }
    /// The requests in this reply that are decided and that somebody here waits for, and whether
    /// the fallback decided.
    fn answers(&self, op: &str, data: &Value) -> Vec<(Ask, bool)> {
        let items = data["items"].as_array().into_iter().flatten();
        let found: Vec<&Value> = match op {
            "request.list" => items.collect(),
            "request.wait" => items
                .map(|signal| &signal["outcome"])
                .chain([&data["current"]])
                .collect(),
            _ => return vec![],
        };
        let found = found.into_iter().filter_map(|r| {
            let ask = self.get(r["id"].as_str()?.parse().ok()?).ok()??;
            let state = r["state"].as_str()?;
            // The owner's word about a session is not for the session.
            if !ask.role.waits() {
                return None;
            }
            if void(state) {
                self.done(ask.request);
                return None;
            }
            settled(ask.role, state).then_some((ask, state == "fallback"))
        });
        found.collect()
    }
    /// Called right before the reply is written out. Clients end this process as soon as they have
    /// it, so what the server should hear is on the disk by then, and only its name is missing.
    /// If it cannot be, an answer does not go out: the session would be started for it again.
    pub fn reply(&self, mut read: Read, call: Option<String>) -> Result<Sending> {
        let now = crate::now();
        read.receipts.iter_mut().for_each(|r| r.at = now);
        (read.at, read.call) = (Some(now), call);
        read.writer = seat::born(std::process::id());
        // One file for all of it, and none of them replaces another.
        let name = Id::new_v4().to_string();
        let bytes = serde_json::to_vec(&read).unwrap_or_default();
        let noted = own::write(&self.0, &format!("{name}{SENT}"), &bytes);
        // A write has taken effect already, and nobody may repeat it for this.
        if read.also.is_empty() {
            noted.as_ref().map_err(|e| {
                Error::Network(format!("Zack cannot note that you read this, so it keeps the answer for now. Is the disk full? {e}"))
            })?;
        }
        Ok(Sending {
            asks: self.clone(),
            name: noted.is_ok().then_some(name),
            read,
        })
    }
    /// The replies that are on their way, or were when their process ended.
    pub fn on_the_way(&self) -> Result<Vec<(String, Read)>> {
        let mut sent = vec![];
        for name in self.0.names()? {
            let Some(name) = name.to_str().and_then(|n| n.strip_suffix(SENT)) else {
                continue;
            };
            let read = self.reading(&format!("{name}{SENT}"));
            sent.extend(read.map(|read| (name.to_owned(), read)));
        }
        Ok(sent)
    }
    fn reading(&self, name: &str) -> Option<Read> {
        let bytes = self.0.read_private(name).ok()?;
        let read: Read = serde_json::from_slice(&bytes).ok()?;
        (read.seat.machine == seat::machine()).then_some(read)
    }
    /// Whether that reply still has no other name.
    pub fn is_sent(&self, name: &str) -> Result<bool> {
        self.holds(&format!("{name}{SENT}"))
    }
    /// It arrived.
    pub fn arrived(&self, name: &str) -> std::io::Result<()> {
        own::rename(&self.0, &format!("{name}{SENT}"), &format!("{name}{READ}"))
    }
    /// It did not arrive, or a person looks after it now.
    pub fn unsent(&self, name: &str) {
        let _ = own::remove(&self.0, format!("{name}{SENT}"));
    }
    /// The requests in all these notes. A session is reading them, or has read them, or it is not
    /// decided yet. Nobody may be started or told for them meanwhile.
    pub fn in_reading(&self) -> Result<HashSet<Id>> {
        self.noted(&[SENT, READ])
    }
    /// Only those that a session has read. A reply on its way proves nothing.
    pub fn have_read(&self) -> Result<HashSet<Id>> {
        self.noted(&[READ])
    }
    /// From one look at the folder. Two of them do not see the same, so nobody compares them.
    fn noted(&self, ends: &[&str]) -> Result<HashSet<Id>> {
        let mut ids = HashSet::new();
        for name in self.0.names()? {
            let Some(name) = name.to_str() else { continue };
            if !ends.iter().any(|end| name.ends_with(end)) {
                continue;
            }
            // It can get its other name in this moment.
            let other = name.strip_suffix(SENT).map(|n| format!("{n}{READ}"));
            let read = self.reading(name);
            let read = read.or_else(|| self.reading(&other?));
            ids.extend(read.iter().flat_map(Read::requests));
        }
        Ok(ids)
    }
    /// What another process has read and could not report. `take` keeps it before the note goes.
    /// Returns whether one is so new that the other process is probably at it right now.
    pub fn unreported(&self, take: impl Fn(&Read) -> Result<()>) -> Result<bool> {
        let mut young = false;
        for name in self.0.names()? {
            if !name.to_str().is_some_and(|n| n.ends_with(READ)) {
                continue;
            }
            let Some(read) = name.to_str().and_then(|n| self.reading(n)) else {
                continue;
            };
            // It is read, whoever says so to the server. Nobody may be woken for it meanwhile.
            for id in read.requests() {
                self.done(id);
            }
            let age = read.receipts.first().map(|r| crate::now() - r.at);
            // An older version does not say who writes it.
            let writes = read.writer.as_deref().is_none_or(seat::runs);
            if writes && age.is_some_and(|age| (0..5).contains(&age.num_seconds())) {
                young = true;
                continue;
            }
            if !read.receipts.is_empty() {
                take(&read)?;
            }
            let _ = own::remove(&self.0, &name);
        }
        Ok(young)
    }
    /// `prime` names what was answered for the whole connection, and only the newest. A session
    /// hears of everything that it asked itself. What nobody here can place is shown to all.
    pub async fn own_lines(&self, client: &Client, seat: Option<&Seat>, brief: &mut Value) {
        /// The server shows four, and fewer if they are long. With one there are no others.
        const CUT: usize = 2;
        const MOST: usize = 4;
        let Some(lines) = brief["lines"].as_array_mut() else {
            return;
        };
        let answer = |line: &Value| -> Option<Id> {
            let line = line.as_str()?.strip_prefix("ANSWERED request ")?;
            line.split(' ').next()?.parse().ok()
        };
        let shown: Vec<Id> = lines.iter().filter_map(answer).collect();
        let first = lines.iter().position(|line| answer(line).is_some());
        let (mut mine, mut strange) = (vec![], vec![]);
        lines.retain(|line| {
            let Some(id) = answer(line) else {
                return true;
            };
            // Read, or the listener's own question. The server may not know it yet.
            if self.holds(&format!("{id}{DONE}")).unwrap_or(false) {
                return false;
            }
            match (self.get(id).ok().flatten(), seat) {
                (Some(ask), Some(seat)) if ask.seat.same(seat) => mine.push(line.clone()),
                (Some(_), Some(_)) => {}
                _ => strange.push(line.clone()),
            }
            false
        });
        if let Some(seat) = seat.filter(|_| shown.len() >= CUT) {
            let mut asks = self.list().unwrap_or_default();
            asks.reverse();
            // Those that the listener knows an answer of come first.
            asks.sort_by_key(|a| a.answered.is_none());
            let other = asks.iter();
            let other = other.filter(|a| a.role.waits() && a.seat.same(seat));
            for ask in other.filter(|a| !shown.contains(&a.request)).take(2 * MOST) {
                if mine.len() >= MOST {
                    break;
                }
                let id = ask.request;
                let reply = client
                    .call_op("request.list", &json!({"id":id}), None)
                    .await;
                let Ok(reply) = reply else { break };
                let state = reply.data()["items"][0]["state"].as_str();
                if let Some(state) = state.filter(|s| settled(ask.role, s) && !void(s)) {
                    mine.push(Value::from(format!("ANSWERED request {id} {state}")));
                }
            }
        }
        strange.truncate(MOST - mine.len().min(MOST));
        let at = first.unwrap_or(0).min(lines.len());
        lines.splice(at..at, mine.into_iter().chain(strange));
        if lines.is_empty() {
            lines.push("Nothing waits for you.".into());
        }
    }
    /// Everything that was answered for this session and that it has not read, as many as fit into
    /// one reply. The same call again gives the rest.
    pub async fn waiting_for(&self, client: &Client, seat: &Seat) -> Result<Value> {
        /// A longer reply goes into a file, and then nobody knows whether it was read.
        const ROOM: usize = 6_000;
        let mine = |a: &Ask| a.role.waits() && a.answered.is_some() && a.seat.same(seat);
        let mut asks = self.list()?;
        asks.retain(mine);
        let (mut items, mut size) = (vec![], 0);
        for ask in &asks {
            let input = json!({"id":ask.request});
            let mut reply = client.call_op("request.list", &input, None).await?;
            let item = reply.body["data"]["items"][0].take();
            size += item.to_string().len() + item.to_string().matches('"').count();
            if size > ROOM && !items.is_empty() {
                break;
            }
            items.push(item);
        }
        let left = asks.len() - items.len();
        Ok(json!({"data":{"items":items,"total_count":asks.len(),"left":left}}))
    }
}
/// The input of `request.list` that means `Asks::waiting_for`. No server sees it.
pub fn asks_for_all(op: &str, input: &Value) -> bool {
    op == "request.list" && *input == json!({"answered":true})
}
/// What this session gets to know. Another session of the connection sees an answer too, and is
/// not the one that waits.
fn reading(seat: Seat, answers: Vec<(Ask, bool)>, also: Vec<Id>) -> Option<Read> {
    let own = answers.into_iter().filter(|(ask, _)| ask.seat.same(&seat));
    let receipts: Vec<Receipt> = own
        .map(|(ask, fallback)| Receipt {
            fallback,
            ..Receipt::new(ask.request, What::Working, &seat)
        })
        .collect();
    (!receipts.is_empty() || !also.is_empty()).then_some(Read {
        seat,
        receipts,
        also,
        at: None,
        call: None,
        writer: None,
    })
}
/// Tells the server about a session, with the issue that it has at work.
pub async fn beat(client: &Client, mut input: Value, on: Option<Id>) -> Result<Reply> {
    if let Some(issue) = on {
        input["issue"] = json!(issue);
        match client.call_op("session.beat", &input, None).await {
            // Nobody shows it to this agent any more. The session is still there.
            Err(e) if e.api_code() == Some(ErrorCode::NotFound) => input["issue"] = Value::Null,
            reply => return reply,
        }
    }
    client.call_op("session.beat", &input, None).await
}
/// Also takes receipts along. What the server has is taken off the list. What it calls undecided
/// stays there, for the next time.
pub async fn report(
    client: &Client,
    session: Id,
    on: Option<Id>,
    state: &str,
    listener: bool,
    receipts: &mut Vec<Receipt>,
) -> Result<()> {
    let unclear = |r: &Receipt| r.why == Some(NotStarted::Unclear);
    let mut from = 0;
    while from < receipts.len() {
        let part = from..receipts.len().min(from + REPORT);
        let input = json!({"session_id":session,"state":state,"listener":listener,
            "receipts":receipts[part.clone()]});
        let undecided: Vec<Id> = match beat(client, input, on).await {
            Ok(reply) => {
                serde_json::from_value(reply.data()["undecided"].clone()).unwrap_or_default()
            }
            // An older server does not know this reason. The card is worth more than that.
            Err(e)
                if e.api_code() == Some(ErrorCode::InvalidInput)
                    && receipts[part.clone()].iter().any(unclear) =>
            {
                let part = receipts[part].iter_mut().filter(|r| unclear(r));
                part.for_each(|r| r.why = None);
                continue;
            }
            // An older server has no place for receipts.
            Err(e) if e.api_code() == Some(ErrorCode::InvalidInput) => vec![],
            Err(e) => return Err(e),
        };
        let kept = receipts.extract_if(part, |r| !undecided.contains(&r.request));
        drop(kept.collect::<Vec<_>>());
        from += undecided.len();
    }
    Ok(())
}
/// Goes into the reply of a question for which this session cannot be woken.
pub fn note(op: &str, input: &Value, reply: &mut Value) {
    if waits_for(op, input).is_some() || got(op, &reply["data"]).is_some() {
        say_lost(reply);
    }
}
pub fn say_lost(reply: &mut Value) {
    if let Some(reply) = reply.as_object_mut() {
        let how = match reply.get("seq").and_then(Value::as_str) {
            Some(seq) => format!(
                "Stay here and wait for it with request.wait and the since \"{seq}\". Then read it with request.list and this id."
            ),
            None => "Stay here and look for it with request.list and this id.".into(),
        };
        let note = format!("Zack cannot wake this session for the answer. {how}");
        reply.insert("note".into(), note.into());
    }
}

/// What a write operation makes a session wait for, before it is sent.
fn waits_for(op: &str, input: &Value) -> Option<(Id, Role)> {
    let role = match op {
        "request.ask" | "request.handoff" => Role::Asked,
        "request.claim" => Role::Claimed,
        _ => return None,
    };
    input["id"].as_str()?.parse().ok().map(|id| (id, role))
}
/// The server picks the id of a key request, so this one is known only afterwards.
fn got(op: &str, data: &Value) -> Option<Id> {
    let asked = op == "key.request" && data["state"] == "pending";
    let id = asked.then(|| data["id"].as_str())??;
    id.parse().ok()
}
/// Ended without an answer: taken back, or nobody decided in time. There is nothing to go on
/// with, so it starts no session and no card says that one works again.
pub fn void(state: &str) -> bool {
    matches!(state, "withdrawn" | "expired")
}
/// Whether a request in this state still lets its session wait.
pub fn settled(role: Role, state: &str) -> bool {
    match state {
        "pending" | "open" | "pending_release" => false,
        "released" => role == Role::Claimed,
        _ => true,
    }
}
