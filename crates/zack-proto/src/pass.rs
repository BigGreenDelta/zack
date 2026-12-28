//! A pass: who may reach what. `zack_core::rights::pass` is the only place that answers.
use crate::Id;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Everything a pass can open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PassKind {
    /// A computer of somebody here.
    Machine,
    /// The computer of somebody else, for a while.
    Visit,
    /// A service that Zack calls, like Railway.
    Service,
    /// A folder of files that lies elsewhere.
    Shelf,
    /// The screen of a computer.
    Screen,
}
/// One thing that a pass opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PassObject {
    pub kind: PassKind,
    pub id: Id,
}
/// How far a pass goes. Each one contains those before it. `Look` and `Work` are names for a closed
/// list of actions, which the module of each kind keeps. What is not on its list is denied.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// The name of the object, and to ask for more.
    Ask,
    Look,
    Work,
}
/// The role of a person. The first one is the strongest.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Admin,
    Member,
}
/// Who has a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PassTo {
    Everyone,
    /// Everybody with this role or a stronger one.
    Role(Role),
    /// A person, and every agent of theirs.
    Person(Id),
    Agent(Id),
}
