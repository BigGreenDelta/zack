//! What the server tells a computer about work that starts by itself. See docs/RUNNER.md.
use crate::Id;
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
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: Id,
    pub number: i64,
    pub rev: String,
    pub project: Id,
    /// Where a person allowed it.
    pub folder: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Known {
    pub status: String,
    pub project: Option<Id>,
    /// It still belongs to this agent, and this computer was the last to begin it.
    pub mine: bool,
    /// Computer, project and folder may still start work.
    pub allowed: bool,
    /// Somebody else changed what is to be done after this computer began it.
    pub changed: bool,
    /// This agent waits for an answer about it.
    pub asked: bool,
}
