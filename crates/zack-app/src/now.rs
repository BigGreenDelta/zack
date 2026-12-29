//! What the agents of this person do right now, as this window knows it. It comes beside the
//! workspace and is no part of it: nothing of it is on the disk, and no undo touches it.
use crate::model::{Agent, AgentState, Db, Issue};
use crate::state::{AgentTab, Screen, State};
use crate::sync::Pace;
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
    /// The sessions of other people's agents that are not idle. None where the server does not say it.
    others: Option<Vec<(String, Presence)>>,
    /// The server's clock when it said so, and ours. Every age counts from here.
    at: Option<(DateTime<Utc>, Instant)>,
    /// The server has not answered for so long that nobody knows.
    pub lost: bool,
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

/// Who is at work right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtWork {
    /// Those that wait for this person.
    pub waiting: usize,
    /// The agents of this person.
    pub working: usize,
    /// The agents of others. What they do, only their people see.
    pub others: usize,
}
impl AtWork {
    pub fn quiet(&self) -> bool {
        *self == Self::default()
    }
}

impl From<Presence> for AgentState {
    fn from(state: Presence) -> Self {
        match state {
            Presence::Working => Self::Working,
            Presence::WaitingForHuman => Self::Waiting,
            Presence::HandingOff => Self::HandingOff,
            Presence::Idle => Self::Idle,
        }
    }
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
        let one = |o: now::Other| (o.session.to_string(), o.state);
        let others = now.others.map(|all| all.into_iter().map(one).collect());
        Self {
            others,
            ..Self::new(all.collect(), now.at)
        }
    }
}
impl Lives {
    pub fn new(all: Vec<Life>, at: DateTime<Utc>) -> Self {
        Self {
            all,
            others: None,
            at: Some((at, Instant::now())),
            lost: false,
        }
    }
    pub fn lost() -> Self {
        Self {
            lost: true,
            ..Self::default()
        }
    }
    /// Whether both say the same, however old they are.
    pub(crate) fn same(&self, other: &Self) -> bool {
        (self.lost, &self.all, &self.others) == (other.lost, &other.all, &other.others)
    }
    #[cfg(any(debug_assertions, feature = "tooling"))]
    pub fn each(&mut self, change: impl FnMut(&mut Life)) {
        self.all.iter_mut().for_each(change);
    }
    #[cfg(any(debug_assertions, feature = "tooling"))]
    pub fn with_others(mut self, others: Vec<(String, Presence)>) -> Self {
        self.others = Some(others);
        self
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
        let table = self.screen == Screen::Agents && self.agent_tab == AgentTab::Agents;
        let lists = self.is_list() || self.open.is_some();
        self.welcome.is_none()
            && self.locked.is_none()
            && (self.wall || self.team || table || lists)
    }
    /// How often the server has to be asked. Without a session of theirs nobody has a line, but the
    /// number of those at work, also of others, stands beside every screen.
    pub(crate) fn wants_lives(&self, visible: bool) -> Option<Pace> {
        let mine = |a: &Agent| self.db.is_mine(&a.id) && a.session.is_some();
        let asks = visible && self.welcome.is_none() && self.locked.is_none();
        let asks = asks && self.db.agents.iter().any(|a| a.session.is_some());
        asks.then(
            || match self.shows_lives() && self.db.agents.iter().any(mine) {
                true => Pace::Line,
                false => Pace::Number,
            },
        )
    }
    /// Takes an answer, or that there is none any more. Returns whether anything looks different.
    pub(crate) fn live_now(&mut self, lives: Lives) -> bool {
        let new = !self.lives.same(&lives);
        self.lives = lives;
        self.settle_lives() || new
    }
    /// The last answer counts, and not the copy of the workspace: it hears nothing from a computer
    /// that died. A session that the answer does not name has ended. What the workspace learned after
    /// the answer counts more. A server that says nothing about the agents of others leaves them as
    /// the workspace has them.
    pub(crate) fn settle_lives(&mut self) -> bool {
        let at = self.lives.at.map(|(at, _)| at);
        if at.is_none() && !self.lives.lost {
            return false;
        }
        let mut changes = vec![];
        for (n, a) in self.db.agents.iter().enumerate() {
            // Without a line to the server a session is in no answer, and only its row speaks for it.
            let silent = a.wake != t!("demo.instantly") || a.session.is_none();
            let younger = at.is_some_and(|at| a.heard.is_some_and(|heard| heard > at));
            let here = |id: &String| Some(id) == a.session.as_ref();
            let mine = self.db.is_mine(&a.id);
            let life = self.lives.all.iter().find(|l| here(&l.session));
            let others = self.lives.others.as_ref();
            // Whoever may not see what it is on hears of it from the workspace.
            let theirs = others.and_then(|all| all.iter().find(|(id, _)| here(id)));
            let known = match mine {
                true => life.is_some(),
                false => theirs.is_some(),
            };
            let told = mine || self.lives.lost || others.is_some();
            if younger || silent && !known || !told {
                continue;
            }
            let issue = life.and_then(|l| self.db.issue(l.issue.as_deref()?));
            let on = issue.map_or_else(String::new, |i| i.id.clone());
            let (state, on) = match (life, theirs) {
                _ if self.lives.lost => (AgentState::Unknown, a.on.clone()),
                (Some(life), _) if mine => (life.state.into(), on),
                (_, Some((_, state))) if !mine => ((*state).into(), a.on.clone()),
                _ => (AgentState::Idle, String::new()),
            };
            if (a.state, &a.on) != (state, &on) {
                changes.push((n, state, on));
            }
        }
        let changed = !changes.is_empty();
        for (n, state, on) in changes {
            let a = &mut self.db.agents[n];
            (a.state, a.on) = (state, on);
        }
        changed
    }
    /// How many agents are at work, and wait for this person. Every place that says it asks here, so
    /// no two of them say something else.
    pub(crate) fn at_work(&self) -> AtWork {
        let has = |id: &str| {
            let mut all = self.db.agents.iter();
            all.any(|a| a.session.as_deref() == Some(id))
        };
        // The workspace has one row for each computer. The answer knows every session there.
        let more = |id: &str, state: Presence| state == Presence::Working && !has(id);
        let lives = self.lives.all.iter();
        let theirs = self.lives.others.iter().flatten();
        let rows = |mine: bool| {
            let rows = self.db.working();
            rows.filter(|a| self.db.is_mine(&a.id) == mine).count()
        };
        AtWork {
            waiting: self.db.waiting().count(),
            working: rows(true) + lives.filter(|l| more(&l.session, l.state)).count(),
            others: rows(false) + theirs.filter(|(id, state)| more(id, *state)).count(),
        }
    }
    /// In how many seconds a word about time on the screen is over.
    pub(crate) fn ages(&self) -> Option<f64> {
        let table = self.screen == Screen::Agents && self.agent_tab == AgentTab::Agents;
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
    /// What the agents of others do nobody tells this person, but whether they are at work.
    #[test]
    fn an_answer_counts_for_every_agent_that_it_speaks_of() {
        let mut s = State::mock();
        let at = Utc::now();
        for a in s.db.agents.iter_mut() {
            (a.session, a.state) = (Some(a.id.clone()), AgentState::Working);
            a.wake = t!("demo.instantly").into();
        }
        let me = s.db.me.clone();
        for w in s.db.who.iter_mut() {
            if !w.human && w.boss.is_empty() {
                w.boss = me.clone();
            }
        }
        let of = |s: &State, id: &str| s.db.agent(id).unwrap().state;
        let own = |id: &&str| s.db.is_mine(id);
        let mine = s.db.agents.iter().map(|a| &*a.id).filter(own);
        let mine: Vec<String> = mine.map(str::to_owned).collect();
        let [ended, young, alone, works, ..] = &mine[..] else {
            panic!("{mine:?}");
        };
        s.db.agent_mut(young).unwrap().heard = Some(at + TimeDelta::seconds(1));
        s.db.agent_mut(alone).unwrap().wake = "On assignment".into();
        let answer = || Lives::new(vec![life(works, Presence::Working, 5, at)], at);
        assert!(s.live_now(answer()));
        assert!(!s.live_now(answer()), "the same again is nothing new");
        assert_eq!(of(&s, ended), AgentState::Idle);
        for id in [young.as_str(), alone, works, "claude-mara"] {
            assert_eq!(of(&s, id), AgentState::Working, "{id}");
        }
        let at_work = |s: &State| (s.at_work().working, s.at_work().others);
        assert_eq!(at_work(&s), (3, 1));
        // This server speaks of the others too.
        let theirs = |all: &[&str]| {
            let all = all.iter().map(|id| ((*id).into(), Presence::Working));
            answer().with_others(all.collect())
        };
        assert!(s.live_now(theirs(&["claude-mara", "a-second-one"])));
        assert_eq!(at_work(&s), (3, 2), "one without a row counts as well");
        assert!(s.live_now(theirs(&[])));
        assert_eq!(of(&s, "claude-mara"), AgentState::Idle);
        assert_eq!(at_work(&s), (3, 0));
        s.live_now(theirs(&["claude-mara"]));
        assert!(s.live_now(Lives::lost()));
        assert_eq!(of(&s, works), AgentState::Unknown);
        assert_eq!(of(&s, "claude-mara"), AgentState::Unknown);
        assert_eq!(at_work(&s).1, 0);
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
