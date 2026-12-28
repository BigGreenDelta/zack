//! What the server tells a computer about work that starts by itself. See docs/RUNNER.md.
use crate::Id;
use serde::{Deserialize, Serialize};

/// What one computer may start, for the agent that is signed in there.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Work {
    /// This computer may start work at all.
    pub on: bool,
    pub folders: Vec<Folder>,
    /// The most urgent first.
    pub issues: Vec<Task>,
    /// The one the caller asked about, if it may still see it.
    pub known: Option<Known>,
}
/// A folder that a person allowed for a project.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Folder {
    pub project: Id,
    pub folder: String,
}
/// An issue in `todo` that belongs to this agent, in a project that may start work.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: Id,
    pub number: i64,
    pub title: String,
    pub rev: String,
    pub project: Id,
    /// Why it does not start. `None`: it may.
    pub held: Option<Held>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    /// Another issue comes first.
    Blocked,
    /// This agent still waits for an answer about it.
    Asked,
    /// No person whose word counts here assigned it and moved it to `todo`.
    Unsaid,
    /// Somebody else changed what is to be done after that person said yes.
    Changed,
    /// Another computer began it, and its files are there.
    Elsewhere,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Known {
    pub status: String,
    /// It still belongs to this agent, and project and folder are still allowed.
    pub mine: bool,
    /// This agent waits for an answer about it.
    pub asked: bool,
}
