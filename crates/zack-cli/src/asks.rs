//! Which session asked what. One private file per request, written before the request is sent, so
//! an answer finds its way back even if everything on this machine died in between.
use crate::{
    dir::Dir,
    error::{Context, Error, Result},
    profile::Store,
    seat::{self, Seat},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
/// Whether a request in this state still lets its session wait.
pub fn settled(role: Role, state: &str) -> bool {
    match state {
        "pending" | "open" | "pending_release" => false,
        "released" => role == Role::Claimed,
        _ => true,
    }
}
