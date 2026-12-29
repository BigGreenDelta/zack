//! What the agents of this person do right now, as this window knows it. It comes beside the
//! workspace and is no part of it: nothing of it is on the disk, and no undo touches it.
use crate::model::{Agent, AgentState, Db, Issue};
use crate::state::{Screen, State};
use chrono::{DateTime, TimeDelta, Utc};
use std::time::Instant;
use zack_i18n::worded;
use zack_proto::{
    Presence,
    now::{self, Doing, FRESH, Now, Standing},
};

/// One open session.
#[derive(Clone, Debug, PartialEq)]
pub struct Life {
    pub session: String,
    /// The lasting IDs of its agent and its issue.
    pub agent: String,
    pub issue: Option<String>,
    pub state: Presence,
    pub doing: Option<Doing>,
    /// When its record last grew.
    pub sign: Option<DateTime<Utc>>,
}
#[derive(Clone, Debug, Default)]
pub struct Lives {
    all: Vec<Life>,
    /// The server's clock when it said so, and ours. Every age counts from here.
    at: Option<(DateTime<Utc>, Instant)>,
}
/// How a session stands, in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub standing: Standing,
    pub words: String,
    /// How old that is.
    pub age: Option<String>,
    /// The same without the time, for whoever listens to it.
    pub said: String,
}

impl From<Now> for Lives {
    fn from(now: Now) -> Self {
        let all = now.sessions.into_iter().map(|s| Life {
            session: s.session.to_string(),
            agent: s.actor.to_string(),
            issue: s.issue.map(|id| id.to_string()),
            state: s.state,
            doing: s.doing,
            sign: s.sign,
        });
        Self::new(all.collect(), now.at)
    }
}
impl Lives {
    pub fn new(all: Vec<Life>, at: DateTime<Utc>) -> Self {
        Self {
            all,
            at: Some((at, Instant::now())),
        }
    }
    #[cfg(any(debug_assertions, feature = "tooling"))]
    pub fn each(&mut self, change: impl FnMut(&mut Life)) {
        self.all.iter_mut().for_each(change);
    }
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
    fn age(&self, life: &Life) -> Option<i64> {
        let (then, since) = self.at?;
        let now = then + TimeDelta::from_std(since.elapsed()).ok()?;
        Some((now - life.sign?).num_seconds())
    }
    pub fn line(&self, life: &Life) -> Line {
        let age = self.age(life);
        let (words, old) = now::parts(life.state, life.doing.as_ref(), age);
        Line {
            standing: now::standing(life.state, age),
            words: worded(&words).into(),
            age: old.map(|age| worded(&age).into()),
            said: worded(&now::line(life.state, life.doing.as_ref(), None)).into(),
        }
    }
    pub fn session(&self, id: &str) -> Option<Line> {
        let life = self.all.iter().find(|l| l.session == id)?;
        Some(self.line(life))
    }
    /// Of several sessions at one issue the one that needs a person most.
    pub fn issue(&self, issue: &Issue) -> Option<Line> {
        let on = |l: &&Life| l.issue.as_deref().is_some_and(|id| issue.is(id));
        let lives = self.all.iter().filter(on);
        // A larger sign is a younger one.
        let first = lives.min_by_key(|l| {
            let age = self.age(l);
            (now::standing(l.state, age), age.unwrap_or(i64::MAX))
        });
        first.map(|life| self.line(life))
    }
    /// Those that need somebody first, as they stand on the large view. Among the same ones the
    /// order stays, whatever they do.
    pub fn sorted(&self) -> Vec<(&Life, Line)> {
        let mut all: Vec<_> = self.all.iter().map(|l| (l, self.line(l))).collect();
        all.sort_by_key(|(_, line)| line.standing);
        all
    }
    /// In how many seconds one of these lines says something else by itself.
    fn ticks(&self) -> Option<f64> {
        let works = self.all.iter().filter(|l| l.state == Presence::Working);
        let ages = works.filter_map(|l| self.age(l)).map(|age| age.max(0));
        let next = ages.map(|age| {
            let step = if age < FRESH { 5 } else { 60 };
            step - age % step
        });
        // A little later, so the clock is past it for certain.
        next.min().map(|s| s as f64 + 0.05)
    }
}

impl State {
    /// Whether a line about a session of this person can be on the screen.
    pub(crate) fn shows_lives(&self) -> bool {
        let table = self.screen == Screen::Agents && !self.vault_tab;
        let lists = self.is_list() || self.open.is_some();
        self.welcome.is_none()
            && self.locked.is_none()
            && (self.wall || self.team || table || lists)
    }
    /// Whether the server has to be asked. Without a session of theirs nobody has a line.
    pub(crate) fn wants_lives(&self, visible: bool) -> bool {
        let mine = |a: &Agent| self.db.is_mine(&a.id) && a.session.is_some();
        visible && self.shows_lives() && self.db.agents.iter().any(mine)
    }
    /// In how many seconds a word about time on the screen is over.
    pub(crate) fn ages(&self) -> Option<f64> {
        let table = self.screen == Screen::Agents && !self.vault_tab;
        let works = |a: &Agent| a.state == AgentState::Working && a.heard.is_some();
        let quiet = (table || self.team) && self.db.agents.iter().any(works);
        let lives = self.lives.ticks().filter(|_| self.shows_lives());
        lives.or_else(|| quiet.then_some(60.0))
    }
    /// What stands beside an agent: what it does, if it is one of yours, and otherwise how long it
    /// has been quiet.
    pub(crate) fn agent_line(&self, a: &Agent) -> Option<Line> {
        let life = a.session.as_deref().and_then(|id| self.lives.session(id));
        life.or_else(|| {
            let words = a.quiet(&self.db)?;
            Some(Line {
                standing: Standing::Quiet,
                said: words.clone(),
                words,
                age: None,
            })
        })
    }
}
/// The name under which a session is seen from afar: its project, or without one its agent.
pub fn title(db: &Db, life: &Life) -> (String, String) {
    let who = db.person(&life.agent).map_or("", |w| &w.name);
    let issue = life.issue.as_deref().and_then(|id| db.issue(id));
    let Some(i) = issue else {
        return (who.into(), String::new());
    };
    let work = format!("{} {}", i.number(), i.title);
    match db.project(&i.project) {
        Some(p) => (p.name.clone(), format!("{work} · {who}")),
        None => (i.number().to_string(), format!("{} · {who}", i.title)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Stored;
    use zack_proto::now::Verb;

    fn life(session: &str, state: Presence, ago: i64, at: DateTime<Utc>) -> Life {
        Life {
            session: session.into(),
            agent: "codex".into(),
            issue: Some("Z-1".into()),
            state,
            doing: Some(Doing {
                verb: Verb::Edit,
                object: Some("src/auth.rs".into()),
            }),
            sign: Some(at - TimeDelta::seconds(ago)),
        }
    }
    #[test]
    fn an_issue_shows_the_session_that_needs_somebody_most() {
        let at = Utc::now();
        let of = |all| Lives::new(all, at);
        let issue = Issue::new("Z-1", "Round up", Stored::InProgress);
        let (old, new) = (
            life("a", Presence::Working, 40, at),
            life("b", Presence::Working, 10, at),
        );
        let line = of(vec![old.clone(), new.clone()]).issue(&issue).unwrap();
        assert_eq!(line.words, "Editing auth.rs");
        assert_eq!(line.age.as_deref(), Some("10 s"));
        let quiet = life("c", Presence::Working, 400, at);
        let line = of(vec![old, new, quiet]).issue(&issue).unwrap();
        assert_eq!(line.standing, Standing::Quiet);
        assert_eq!(line.words, "Last: Editing auth.rs");
        assert_eq!(line.age.as_deref(), Some("6 min"));
        let other = Issue::new("Z-2", "Other", Stored::InProgress);
        assert_eq!(of(vec![]).issue(&issue), None);
        assert_eq!(
            of(vec![life("a", Presence::Idle, 1, at)]).issue(&other),
            None
        );
    }
    #[test]
    fn it_ticks_when_a_word_changes_and_not_before() {
        let at = Utc::now();
        let ticks = |state, ago| Lives::new(vec![life("a", state, ago, at)], at).ticks();
        assert_eq!(ticks(Presence::Working, 7), Some(3.05));
        assert_eq!(ticks(Presence::Working, 130), Some(50.05));
        assert_eq!(ticks(Presence::Idle, 7), None);
        assert_eq!(ticks(Presence::WaitingForHuman, 7), None);
    }
}
