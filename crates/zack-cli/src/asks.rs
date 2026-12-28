//! Which session asked what. One private file per request, written before the request is sent, so
//! an answer finds its way back even if everything on this machine died in between.
use crate::{
    client::Client,
    dir::Dir,
    door::own,
    error::{Error, Result},
    profile::Store,
    seat::{self, Host, Seat},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zack_proto::{ErrorCode, Id, Time};

const ASKS: &str = "asks";
/// Of the files here and of those in `wakes`. A file with another one is left as it is, and wakes
/// nobody.
pub const VERSION: u32 = 1;
/// An answer that the agent has read, until the server knows it too.
const READ: &str = ".read";
/// This request is over for good. Whoever sends it again gets the old reply from the server and
/// would look like somebody who waits. The server keeps those replies for ever, so this stays too.
const DONE: &str = ".done";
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
    /// The server has it. Without that it may never have got there.
    #[serde(default)]
    pub known: bool,
}
impl Ask {
    /// The session can still get the news.
    pub fn ready(&self) -> bool {
        let here = matches!(self.left, Left::No | Left::Open);
        self.role.waits() && self.answered.is_some() && self.woken.is_none() && here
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
}

/// For the card of the person who answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub request: Id,
    pub state: What,
    pub at: Time,
    pub client: Host,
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
}
/// A file that this version cannot read, and what it still says.
pub struct Strange {
    pub request: Id,
    pub host: Option<Host>,
    pub session: Option<Id>,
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
                session: host.zip(session).map(|(h, s)| seat::known_as(h, s)),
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
        let ids = names.iter().filter_map(|name| {
            let id = name.to_str()?.strip_suffix(".json")?;
            id.parse::<Id>().ok()
        });
        let mut files = vec![];
        for id in ids {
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
        "request.takeover",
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
                // The question is still asked, and `LOST` says what to do.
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
        let answers: Vec<Ask> = answers.collect();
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
            self.stand(seat, op, input);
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
    fn stand(&self, seat: &Seat, op: &str, input: &Value) {
        let Some(issue) = input["id"].as_str().and_then(|id| id.parse().ok()) else {
            return;
        };
        match op {
            "issue.transition" if input["status"] == "in_progress" => {
                let _ = self.begin(issue, Role::Stand, false, seat.clone());
            }
            "issue.transition" => self.forget(issue),
            "issue.update" if input["patch"]["stand"].is_object() => self.forget(issue),
            _ => {}
        }
    }
    /// The requests in this reply that are decided and that somebody here waits for.
    fn answers(&self, op: &str, data: &Value) -> Vec<Ask> {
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
            settled(ask.role, state).then_some(ask)
        });
        found.collect()
    }
    /// The reply is written out, so nobody has to wake the session for it. Clients end this process
    /// right after a reply. What the server should hear is on the disk by then, and if this process
    /// does not come to it, the listener says it.
    pub async fn read(&self, client: &Client, mut read: Read) {
        let at = crate::now();
        read.receipts.iter_mut().for_each(|r| r.at = at);
        let name = read.receipts.first();
        let name = name.map(|r| format!("{}{READ}", r.request));
        let bytes = serde_json::to_vec(&read).unwrap_or_default();
        // On a full disk only the word about it can get lost. The answer was read all the same.
        let name = name.filter(|name| own::write(&self.0, name, &bytes).is_ok());
        let ids = read.receipts.iter().map(|r| r.request);
        for id in ids.chain(read.also) {
            self.done(id);
        }
        match report(client, read.seat.id(), "working", true, &mut read.receipts).await {
            Ok(()) => drop(name.map(|name| own::remove(&self.0, name))),
            Err(e) => eprintln!("Zack cannot report that the work goes on: {e}"),
        }
    }
    /// What another process has read and could not report. `take` keeps it before the note goes.
    /// Returns whether one is so new that the other process is probably at it right now.
    pub fn unreported(&self, take: impl Fn(&Read) -> Result<()>) -> Result<bool> {
        let mut young = false;
        for name in self.0.names()? {
            if !name.to_str().is_some_and(|n| n.ends_with(READ)) {
                continue;
            }
            let bytes = self.0.read_private(&name).unwrap_or_default();
            let read: Option<Read> = serde_json::from_slice(&bytes).ok();
            let read = read.filter(|r| r.seat.machine == seat::machine());
            let Some(read) = read else { continue };
            let age = read.receipts.first().map(|r| crate::now() - r.at);
            if age.is_some_and(|age| (0..5).contains(&age.num_seconds())) {
                young = true;
                continue;
            }
            for receipt in &read.receipts {
                self.done(receipt.request);
            }
            take(&read)?;
            let _ = own::remove(&self.0, &name);
        }
        Ok(young)
    }
    /// `prime` names what was answered for the whole connection. A session hears only of what it
    /// asked itself, or what nobody here can place.
    pub fn own_lines(&self, seat: Option<&Seat>, brief: &mut Value) {
        let Some(lines) = brief["lines"].as_array_mut() else {
            return;
        };
        lines.retain(|line| {
            let mut words = line.as_str().unwrap_or_default().split(' ');
            let id = words.next() == Some("ANSWERED") && words.next() == Some("request");
            let id = id.then(|| words.next()?.parse().ok()).flatten();
            // Read, or the listener's own question. The server may not know it yet.
            if id.is_some_and(|id| self.holds(&format!("{id}{DONE}")).unwrap_or(false)) {
                return false;
            }
            let ask = id.and_then(|id| self.get(id).ok().flatten());
            let other = |ask: Ask| seat.is_some_and(|s| !s.same(&ask.seat));
            !ask.is_some_and(other)
        });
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
fn reading(seat: Seat, answers: Vec<Ask>, also: Vec<Id>) -> Option<Read> {
    let own = answers.into_iter().filter(|ask| ask.seat.same(&seat));
    let receipts: Vec<Receipt> = own
        .map(|ask| Receipt {
            request: ask.request,
            state: What::Working,
            at: crate::now(),
            client: seat.host,
        })
        .collect();
    (!receipts.is_empty() || !also.is_empty()).then_some(Read {
        seat,
        receipts,
        also,
    })
}
/// Tells the server about a session. What it has is taken off the list.
pub async fn report(
    client: &Client,
    session: Id,
    state: &str,
    listener: bool,
    receipts: &mut Vec<Receipt>,
) -> Result<()> {
    while !receipts.is_empty() {
        let part = receipts.len().min(REPORT);
        let input = json!({"session_id":session,"state":state,"listener":listener,
            "receipts":receipts[..part]});
        match client.call_op("session.beat", &input, None).await {
            // An older server has no place for receipts.
            Err(e) if e.api_code() != Some(ErrorCode::InvalidInput) => return Err(e),
            _ => drop(receipts.drain(..part)),
        }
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
        reply.insert("note".into(), LOST.into());
    }
}
const LOST: &str = "Zack cannot wake this session for the answer. Stay here and wait for it with request.wait and this id.";

/// What a write operation makes a session wait for, before it is sent.
fn waits_for(op: &str, input: &Value) -> Option<(Id, Role)> {
    let role = match op {
        "request.ask" | "request.handoff" | "request.takeover" => Role::Asked,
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
