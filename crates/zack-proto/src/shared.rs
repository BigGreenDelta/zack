//! What a server asks the listener on a computer about a folder that a person shared from it, and
//! what comes back. The listener answers only for folders on its own list.
use crate::{Id, Time};
use serde::{Deserialize, Serialize};

/// How long the server holds a question for work that is not there yet, in seconds.
pub const HELD: u64 = 25;
/// The largest file that travels.
pub const LARGEST: usize = 4 * 1024 * 1024 - 1024;

/// One thing that the server wants to know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: Id,
    /// The folder as it stands on the list of the computer.
    pub root: String,
    /// An agent on another computer wants it. Then the switch for agents there counts as well.
    pub elsewhere: bool,
    pub want: Want,
}
/// Paths lead from the folder down, with `/` on every system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Want {
    List {
        path: String,
        most: usize,
    },
    Find {
        paths: Vec<String>,
        words: Vec<String>,
        most: usize,
    },
    Read {
        path: String,
    },
}
/// The answer to `List` and `Find`. To `Read` it is the bytes of the file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub more: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub folder: bool,
    pub changed: Option<Time>,
}
/// How it went, as the query of the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    /// Not there, or it leads out of the folder. The server learns no more.
    Gone,
    TooLarge,
    /// Nobody there allowed agents of other computers.
    NoAgents,
    /// No person there shares this folder, or not any more.
    Unshared,
}
