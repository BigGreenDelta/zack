//! What the page Access shows: who may use what, and until when.
//!
//! The server collects it in `zack_server::access`, where every kind of thing adds its own. Whoever
//! draws it, the browser, the app or its map, goes by this and knows no kind of its own.
use crate::{Id, Level, PassKind, Time};
use serde::{Deserialize, Serialize};

/// A newer server may add fields. An app that is one version behind still has to read this.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    pub things: Vec<Thing>,
}
/// Something that somebody may use: a computer, a service, a folder, the screen of a visitor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
    pub kind: PassKind,
    pub id: Id,
    pub name: String,
    /// One line that says what it is.
    pub about: String,
    /// The computer it is, by the name that its agents have for it.
    pub at: Option<String>,
    pub state: Stands,
    /// Where on this server more can be decided about it.
    pub page: Option<String>,
    /// It can go as a whole. That is another question than who may use it.
    pub removable: bool,
    /// Who may use it. Nobody, when this is empty.
    pub ways: Vec<Way>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stands {
    On,
    Off,
    /// It lets nobody in.
    Closed,
    /// Somebody ended it here, and it has not said yet that it did so.
    Closing,
    Leaving,
    /// Somebody has to sign in there again first.
    SignIn,
    /// Nobody has come through yet, like a link that nobody opened.
    Waiting,
}
/// That somebody may use a thing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    /// The pass. A way that is the thing itself has the ID of the thing.
    pub id: Id,
    pub to: Receiver,
    pub level: Level,
    /// Only this part of the thing.
    pub part: Option<String>,
    pub since: Time,
    /// `None` is until somebody ends it.
    pub until: Option<Time>,
    /// It ends with this issue, `Z-12`.
    pub issue: Option<i64>,
    pub used: Option<Time>,
    /// Whether whoever reads this may end it.
    pub ends: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Receiver {
    Everyone,
    Owners,
    Admins,
    Members,
    Person {
        id: Id,
        name: String,
        /// Every agent of theirs as well.
        agents: bool,
        /// Whoever reads this.
        me: bool,
    },
    Agent {
        id: Id,
        name: String,
        of: String,
    },
}
/// One press. It only ever takes away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct End {
    pub kind: PassKind,
    pub thing: Id,
    /// This way, or the whole thing.
    pub way: Option<Id>,
}

// The words, so that the browser and the app say the same.
impl Thing {
    /// What is true now, and what was only asked for.
    pub fn says(&self) -> &'static str {
        match (self.kind, self.state) {
            (PassKind::Visit, Stands::On) => "Shows the screen now",
            (PassKind::Visit, _) => "Waits for the customer",
            (PassKind::Service | PassKind::Shelf, Stands::On) => "Connected",
            (_, Stands::On) => "On",
            (_, Stands::Off) => "Off",
            (_, Stands::Closed) => "Closed. Only somebody at this computer can open it again",
            (_, Stands::Closing) => "Asked to close. It has not looked since",
            (_, Stands::Leaving) => "Removed. It has not looked since",
            (_, Stands::SignIn) => "Somebody has to sign in there again",
            (_, Stands::Waiting) => "Waits",
        }
    }
    /// The name, where nobody here knows one as well.
    pub fn title(&self) -> &str {
        match self.name.as_str() {
            "" => "A customer",
            name => name,
        }
    }
    /// How far somebody may go with it.
    pub fn may(&self, level: Level) -> &'static str {
        match (level, self.kind) {
            (Level::Ask, _) => "May ask",
            (Level::Look, _) => "May look",
            (Level::Work, PassKind::Machine | PassKind::Screen) => "May work there",
            (Level::Work, _) => "May change things",
        }
    }
}
impl Receiver {
    pub fn words(&self) -> String {
        match self {
            Self::Everyone => "Everyone here".into(),
            Self::Owners => "Owners".into(),
            Self::Admins => "Admins".into(),
            Self::Members => "Members".into(),
            Self::Person {
                me: true, agents, ..
            } => match agents {
                true => "You and your agents".into(),
                false => "You".into(),
            },
            Self::Person { name, agents, .. } => match agents {
                true => format!("{name} and their agents"),
                false => name.clone(),
            },
            Self::Agent { name, of, .. } => format!("{name}, agent of {of}"),
        }
    }
}
impl Access {
    /// Takes away what this press ends, as far as anybody can know it before the server answers.
    pub fn take(&mut self, end: &End) {
        let at = |t: &Thing| t.kind == end.kind && t.id == end.thing;
        let Some(n) = self.things.iter().position(at) else {
            return;
        };
        let thing = &mut self.things[n];
        match (end.way, end.kind) {
            (None, PassKind::Machine) => {
                thing.state = Stands::Leaving;
                thing.removable = false;
                thing.ways.clear();
            }
            // The computer has to hear of it before it is closed.
            (Some(way), PassKind::Machine) if way == thing.id => {
                thing.state = Stands::Closing;
                thing.ways.iter_mut().for_each(|w| w.ends &= w.id != way);
            }
            (None, _) | (_, PassKind::Visit) => drop(self.things.remove(n)),
            (Some(way), _) => thing.ways.retain(|w| w.id != way),
        }
    }
}
