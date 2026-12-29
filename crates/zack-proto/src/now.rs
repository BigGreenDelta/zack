//! What an agent does right now. Its computer says it, and only its own person reads it.
//!
//! These are routes and no operations: a line that changes every few seconds needs no receipt, wakes
//! nobody and is no history.
use crate::{Id, Presence, Time};
use serde::{Deserialize, Serialize};

/// The longest object, in characters.
pub const OBJECT: usize = 60;
/// How many sessions one computer may name at once.
pub const SESSIONS: usize = 100;
/// After this many seconds without a sign it is what the session did last, not what it does.
pub const FRESH: i64 = 60;
/// After this many minutes without a sign a session at work is quiet.
pub const QUIET: i64 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verb {
    Read,
    Edit,
    Run,
    Search,
    Web,
    /// Another agent works for it.
    Delegate,
    Zack,
    /// A tool this list does not know.
    Tool,
}
impl Verb {
    pub const ALL: [Self; 8] = [
        Self::Read,
        Self::Edit,
        Self::Run,
        Self::Search,
        Self::Web,
        Self::Delegate,
        Self::Zack,
        Self::Tool,
    ];
    /// As it stands on the wire and in the database.
    pub fn code(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::Run => "run",
            Self::Search => "search",
            Self::Web => "web",
            Self::Delegate => "delegate",
            Self::Zack => "zack",
            Self::Tool => "tool",
        }
    }
}

/// One thing a session did. The object is a file, relative to the folder of the session, or a
/// program with a word like `test`. Never an argument, an output or anything somebody wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    pub verb: Verb,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
}
impl Doing {
    /// Whether it may be kept: short and in one line.
    pub fn plain(&self) -> bool {
        self.object.as_ref().is_none_or(|object| {
            (1..=OBJECT).contains(&object.chars().count()) && !object.chars().any(char::is_control)
        })
    }
    /// The one place that turns it into words.
    pub fn words(&self) -> String {
        let object = self.object.as_deref();
        // The folder says little on a card.
        let file = object.map(|o| o.rsplit(['/', '\\']).next().unwrap_or(o));
        match (self.verb, object, file) {
            (Verb::Read, _, Some(file)) => format!("Reading {file}"),
            (Verb::Read, ..) => "Reading a file".into(),
            (Verb::Edit, _, Some(file)) => format!("Editing {file}"),
            (Verb::Edit, ..) => "Editing a file".into(),
            (Verb::Run, Some(program), _) => format!("Running {program}"),
            (Verb::Run, ..) => "Running a command".into(),
            (Verb::Search, ..) => "Searching the files".into(),
            (Verb::Web, ..) => "Looking on the web".into(),
            (Verb::Delegate, ..) => "Working with a helper".into(),
            (Verb::Zack, ..) => "Writing in Zack".into(),
            (Verb::Tool, ..) => "Using a tool".into(),
        }
    }
}

/// What a computer tells about its sessions.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Told {
    pub sessions: Vec<Did>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Did {
    /// The id under which `session.beat` knows it.
    pub session: Id,
    /// `None` when its record says nothing this version understands.
    pub doing: Option<Doing>,
    /// Seconds since its record last grew, by the clock of that computer alone. `None` for a client
    /// that keeps no record Zack can read.
    pub ago: Option<u32>,
}
/// The sessions of these that the server has as open. It wants a whole `session.beat` for the rest.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Heard {
    pub known: Vec<Id>,
}

/// The answer to a person, or to an agent about itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Now {
    /// The server's clock. Every age counts from here.
    pub at: Time,
    pub sessions: Vec<Live>,
    /// For a person: which sessions of other people's agents are not idle. What they do stays with
    /// their people. None from a server that does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others: Option<Vec<Other>>,
}
/// A session of somebody else's agent. Everybody has its row in the workspace, so this tells only
/// what is still true of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Other {
    pub session: Id,
    pub state: Presence,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Live {
    /// The id of the `agent_session`.
    pub session: Id,
    pub actor: Id,
    /// Only while it is open and its reader may see it.
    pub issue: Option<Id>,
    pub state: Presence,
    pub doing: Option<Doing>,
    /// When the record of the session last grew.
    pub sign: Option<Time>,
}

/// How a session stands for whoever looks. The order is the order on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    Needs,
    Quiet,
    Working,
    Idle,
}
/// How it stands `age` seconds after its last sign. Without one nobody calls it quiet.
pub fn standing(state: Presence, age: Option<i64>) -> Standing {
    match state {
        Presence::WaitingForHuman => Standing::Needs,
        Presence::Working if age.is_some_and(|age| age >= QUIET * 60) => Standing::Quiet,
        Presence::Working => Standing::Working,
        Presence::HandingOff | Presence::Idle => Standing::Idle,
    }
}
/// The line under a session: what it does and since when, or what it did last. The age is always
/// there, because a record cannot say that a question waits in a window.
pub fn line(state: Presence, doing: Option<&Doing>, age: Option<i64>) -> String {
    match parts(state, doing, age) {
        (words, Some(age)) => format!("{words} · {age}"),
        (words, None) => words,
    }
}
/// The words of the line and the age behind them. Where a line is too long, the words are cut.
pub fn parts(state: Presence, doing: Option<&Doing>, age: Option<i64>) -> (String, Option<String>) {
    match state {
        Presence::WaitingForHuman => return ("Waiting for you".into(), None),
        Presence::HandingOff => return ("Waiting for another agent".into(), None),
        Presence::Idle => return ("Idle".into(), None),
        Presence::Working => {}
    }
    let old = age.filter(|age| *age >= FRESH);
    match (doing.map(Doing::words), old) {
        (None, None) => ("Working".into(), None),
        (None, Some(age)) => (format!("Quiet for {}", since(age)), None),
        (Some(words), None) => (words, age.map(since)),
        (Some(words), Some(age)) => (format!("Last: {words}"), Some(since(age))),
    }
}
/// Steps of five seconds, so a line that nobody touches does not change with every look.
pub fn since(age: i64) -> String {
    match age.max(0) {
        ..5 => "now".into(),
        age @ 5..60 => format!("{} s", age / 5 * 5),
        age @ 60..3600 => format!("{} min", age / 60),
        age => format!("{} h", age / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_what_is_known_and_since_when() {
        let edit = Doing {
            verb: Verb::Edit,
            object: Some("src/views/auth.rs".into()),
        };
        let run = Doing {
            verb: Verb::Run,
            object: Some("cargo test".into()),
        };
        let at = |doing: Option<&Doing>, age| line(Presence::Working, doing, age);
        assert_eq!(at(Some(&edit), Some(8)), "Editing auth.rs · 5 s");
        assert_eq!(at(Some(&edit), Some(-3)), "Editing auth.rs · now");
        assert_eq!(at(Some(&run), Some(59)), "Running cargo test · 55 s");
        assert_eq!(at(Some(&run), Some(60)), "Last: Running cargo test · 1 min");
        assert_eq!(at(None, Some(10)), "Working");
        assert_eq!(at(None, Some(7300)), "Quiet for 2 h");
        assert_eq!(at(None, None), "Working");
        // A state that is known wins over what the session did before.
        let waits = line(Presence::WaitingForHuman, Some(&edit), Some(8));
        assert_eq!(waits, "Waiting for you");
        assert_eq!(standing(Presence::Working, Some(299)), Standing::Working);
        assert_eq!(standing(Presence::Working, Some(300)), Standing::Quiet);
        assert!(Standing::Needs < Standing::Quiet && Standing::Working < Standing::Idle);
    }
    #[test]
    fn the_codes_are_the_words_on_the_wire() {
        for verb in Verb::ALL {
            assert_eq!(serde_json::to_value(verb).unwrap(), verb.code());
        }
    }
    #[test]
    fn a_long_or_broken_object_is_not_kept() {
        let with = |object: &str| Doing {
            verb: Verb::Read,
            object: Some(object.into()),
        };
        assert!(with(&"ü".repeat(OBJECT)).plain());
        for bad in ["", "a\nb", &"a".repeat(OBJECT + 1)] {
            assert!(!with(bad).plain(), "{bad:?}");
        }
    }
}
