//! What a server asks the listener on a computer about a folder that a person shared from it, and
//! what comes back. The listener answers only for folders on its own list.
use crate::{Id, Time};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How long the server holds a question for work that is not there yet, in seconds.
pub const HELD: u64 = 25;
/// The largest file that travels.
pub const LARGEST: usize = 4 * 1024 * 1024 - 1024;

/// What the listener hears when it asks for work.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub job: Option<Job>,
    /// The folders of this computer that its person still shares in Zack. Every other one goes from
    /// the list of the computer.
    pub shared: Vec<String>,
}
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
    /// What these are, without those that nobody may see.
    About {
        paths: Vec<String>,
    },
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
/// The answer to `About`, `List` and `Find`. To `Read` it is the bytes of the file.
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
    /// It is no file.
    Folder,
    /// Nobody there allowed agents of other computers.
    NoAgents,
    /// No person there shares this folder, or not any more.
    Unshared,
}

/// Cuts what `file.read` or `file.find` says until it fits, and `next` or `more` tells that there is
/// more. Nothing of it may wait in a file or on the server, where an end of the access would not reach
/// it. `false`: it is the answer of another operation.
pub fn cut(op: &str, value: &mut Value, fits: impl Fn(&Value) -> bool) -> bool {
    if !matches!(op, "file.read" | "file.find") {
        return false;
    }
    if fits(value) {
        return true;
    }
    if let Some(text) = value["data"]["text"].as_str().map(str::to_owned) {
        let from = value["data"]["from"].as_u64().unwrap_or(0);
        let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let (mut fine, mut long) = (0, ends.len());
        while fine + 1 < long {
            let half = (fine + long) / 2;
            value["data"]["text"] = text[..ends[half]].into();
            value["data"]["next"] = (from + half as u64).into();
            match fits(value) {
                true => fine = half,
                false => long = half,
            }
        }
        value["data"]["text"] = text[..ends[fine]].into();
        value["data"]["next"] = (from + fine as u64).into();
        return true;
    }
    for list in ["files", "folders"] {
        while !fits(value) {
            let rows = value["data"].get_mut(list).and_then(Value::as_array_mut);
            if rows.and_then(Vec::pop).is_none() {
                break;
            }
            value["data"]["more"] = true.into();
        }
    }
    true
}
