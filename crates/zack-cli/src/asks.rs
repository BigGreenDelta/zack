//! Which session asked what. One private file per request, written before the request is sent, so
//! an answer finds its way back even if everything on this machine died in between.
use crate::{
    dir::Dir,
    error::{Context, Error, Result},
    profile::Store,
    seat::{self, Seat},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::ErrorKind;
use zack_proto::{Id, Time};

const ASKS: &str = "asks";
/// After that nobody waits any more. The longest deadline of a question is shorter.
const KEEP_DAYS: i64 = 30;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub at: Time,
    /// A person decided, and not another agent or the clock.
    pub person: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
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
    /// Nothing on this machine can wake the session. The answer waits for its next start.
    #[serde(default)]
    pub left: bool,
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
    /// A repeated call of another session changes nothing: the first one waits.
    pub fn begin(&self, request: Id, role: Role, person: bool, seat: Seat) -> Result<bool> {
        if self.get(request)?.is_some() {
            return Ok(false);
        }
        self.save(&Ask {
            request,
            role,
            seat,
            at: crate::now(),
            person,
            answered: None,
            woken: None,
            left: false,
        })?;
        Ok(true)
    }
    pub fn save(&self, ask: &Ask) -> Result<()> {
        let bytes = serde_json::to_vec(ask).map_err(|_| Error::invalid("ask"))?;
        self.0.write(Self::name(ask.request), &bytes, 0o600)
    }
    pub fn get(&self, request: Id) -> Result<Option<Ask>> {
        match self.0.read_private(Self::name(request)) {
            // One from a newer version or from another computer is not ours.
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)
                .ok()
                .filter(|ask: &Ask| ask.seat.machine == seat::machine())),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }
    /// Whether there was one.
    pub fn done(&self, request: Id) -> bool {
        self.0.remove(Self::name(request)).is_ok()
    }
    pub fn list(&self) -> Result<Vec<Ask>> {
        let mut asks = vec![];
        for name in self.0.names()? {
            let id = name.to_str().and_then(|n| n.strip_suffix(".json"));
            let Some(id) = id.and_then(|n| n.parse().ok()) else {
                continue;
            };
            if let Some(ask) = self.get(id)? {
                asks.push(ask);
            }
        }
        asks.sort_by_key(|a| (a.at, a.request));
        Ok(asks)
    }
    pub fn expire(&self) -> Result<()> {
        for ask in self.list()? {
            if crate::now() - ask.at > chrono::Duration::days(KEEP_DAYS) {
                match self.0.remove(Self::name(ask.request)) {
                    Err(e) if e.kind() != ErrorKind::NotFound => return Err(e).at("ask"),
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

/// Operations that can make a session wait or end its waiting. None of them carries a secret.
pub fn concerns(op: &str) -> bool {
    const OPS: &[&str] = &[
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
/// What the calls of a session mean for it.
impl Asks {
    /// Before the writes are sent. Returns what is new, for `sent`.
    pub fn sending(&self, seat: &Seat, writes: &[(&str, &Value)]) -> Vec<Id> {
        let mut begun = vec![];
        for (op, input) in writes {
            let Some((id, role)) = waits_for(op, input) else {
                continue;
            };
            match self.begin(id, role, *op != "request.handoff", seat.clone()) {
                Ok(true) => begun.push(id),
                Ok(false) => {}
                // The agent can still wait for the answer itself.
                Err(e) => eprintln!("Zack cannot note who asked: {e}"),
            }
        }
        begun
    }
    /// After the replies. `refused` means that the server took none of the writes.
    pub fn sent(
        &self,
        seat: &Seat,
        begun: &[Id],
        refused: bool,
        replies: &[(&str, &Value, &Value)],
    ) {
        if refused {
            for id in begun {
                self.done(*id);
            }
            return;
        }
        for (op, input, data) in replies {
            if let Some(id) = got(op, data) {
                let _ = self.begin(id, Role::Asked, true, seat.clone());
            }
            self.stand(seat, op, input);
            // Some are decided at once, for example work that needs no release.
            let id = data["id"].as_str().and_then(|id| id.parse().ok());
            if let (Some(id), Some(state)) = (id, data["state"].as_str())
                && begun.contains(&id)
                && let Ok(Some(ask)) = self.get(id)
                && settled(ask.role, state)
            {
                self.done(id);
            }
        }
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
            "issue.transition" => {
                self.done(issue);
            }
            "issue.update" if input["patch"]["stand"].is_object() => {
                self.done(issue);
            }
            _ => {}
        }
    }
    /// The requests in this reply that are decided and that somebody here waits for.
    pub fn answers(&self, op: &str, data: &Value) -> Vec<Ask> {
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
            if void(state) {
                self.done(ask.request);
                return None;
            }
            settled(ask.role, state).then_some(ask)
        });
        found.collect()
    }
    /// The session has read these, so nobody has to wake it for them. Returns what to tell the
    /// server. Another session of the connection sees an answer too, and is not the one that waits.
    pub fn read(&self, seat: &Seat, answers: Vec<Ask>) -> Option<Value> {
        let mine = answers
            .into_iter()
            .filter(|ask| ask.seat.session == seat.session);
        let receipts: Vec<Value> = mine
            .filter(|ask| self.done(ask.request))
            .map(|ask| {
                json!({"request":ask.request,"state":"working","at":crate::now(),
                    "client":seat.host.name()})
            })
            .collect();
        (!receipts.is_empty()).then(|| {
            json!({"session_id":seat.id(),"state":"working","listener":true,"receipts":receipts,
                "client":seat.host.command()})
        })
    }
}

/// What a write operation makes a session wait for, before it is sent.
pub fn waits_for(op: &str, input: &Value) -> Option<(Id, Role)> {
    let role = match op {
        "request.ask" | "request.handoff" | "request.takeover" => Role::Asked,
        "request.claim" => Role::Claimed,
        _ => return None,
    };
    input["id"].as_str()?.parse().ok().map(|id| (id, role))
}
/// The server picks the id of a key request, so this one is known only afterwards.
pub fn got(op: &str, data: &Value) -> Option<Id> {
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
