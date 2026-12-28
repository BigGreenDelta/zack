//! What the server tells a computer about work that starts by itself. See docs/RUNNER.md.
use crate::{Id, Time};
use serde::{Deserialize, Serialize};

/// What one computer may start, for the agent that is signed in there.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Work {
    /// This computer may start work at all.
    pub on: bool,
    /// What may start now, the most urgent first.
    pub issues: Vec<Task>,
    /// The one the caller asked about, if it may still see it.
    pub known: Option<Known>,
    /// Of what the caller holds, the ones that a person gave to another agent.
    #[serde(default)]
    pub leaving: Vec<Leaving>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Leaving {
    pub id: Id,
    /// Which of its runs this is.
    pub run: String,
    pub number: i64,
    /// Where its files may be taken from, if they may leave at all.
    pub folder: Option<String>,
    /// Somebody else is at it already.
    pub gone: bool,
    /// The person who has it now, if it is a person.
    #[serde(default)]
    pub person: Option<String>,
}
/// What a computer says once when it gives a run away.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Left {
    pub issue: Id,
    pub run: String,
    /// All its files, on the remote.
    pub commit: Option<String>,
}
/// What the session of an agent has said and done so far on an issue.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Said {
    pub issue: Id,
    pub steps: Vec<crate::dto::Step>,
    /// How many keys were taken out of it.
    pub keys: u32,
}
/// Who had it before, and the last files that somebody handed over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Handed {
    pub from: String,
    pub files: Option<Files>,
    #[serde(default)]
    pub talk: Option<Talk>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Talk {
    pub steps: i64,
    pub keys: i64,
    /// This agent may read it. Otherwise the person it came from was asked.
    pub open: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Files {
    pub commit: String,
    pub at: Time,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: Id,
    pub number: i64,
    pub rev: String,
    pub project: Id,
    /// Where a person allowed it.
    pub folder: String,
    #[serde(default)]
    pub handed: Option<Handed>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Known {
    pub status: String,
    /// It still belongs to this agent, and this computer was the last to begin it.
    pub mine: bool,
    /// Where a person allows it now, as long as computer and project may start work.
    pub folder: Option<String>,
    /// Somebody else changed what is to be done after this computer began it.
    pub changed: bool,
    /// This agent waits for an answer about it.
    pub asked: bool,
}
