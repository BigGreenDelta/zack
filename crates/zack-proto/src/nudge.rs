//! What a person says to a session of their own agent that went quiet.
//!
//! These are routes and no operations: no agent can say it to another one, and nobody else hears it.
use crate::Id;
use serde::{Deserialize, Serialize};

/// After this many minutes the word is no longer passed on.
pub const FRESH: i32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nudge {
    /// How far it is. It answers with a comment.
    Ask,
    /// Do nothing more.
    Stop,
}
impl Nudge {
    /// As it stands in the database.
    pub fn code(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Stop => "stop",
        }
    }
    /// What the agent reads.
    pub fn words(self, issue: Option<Id>) -> String {
        let on = issue
            .map(|id| format!(" on issue {id}"))
            .unwrap_or_default();
        match self {
            Self::Ask => format!(
                "Zack: your person sees nothing new from you{on} and asks how far you are. Say in one or two sentences what you do and what holds you up, as a comment in Zack, then go on."
            ),
            Self::Stop => format!(
                "Zack: your person says stop{on}. Start nothing new, leave nothing half done that breaks something, write the Stand if you have an issue, and end your turn."
            ),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Say {
    pub nudge: Nudge,
}
/// One of them, for the listener of the computer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Said {
    /// The id under which `session.beat` knows the session.
    pub session: Id,
    pub nudge: Nudge,
    pub issue: Option<Id>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Taken {
    pub nudges: Vec<Said>,
}
