//! Who goes where right now: the points and the ways of the map, and where each one stands on it.
//! Nothing here draws, so a test can ask whether two names overlap.
use crate::model::*;
use crate::theme::Bead;
use chrono::{DateTime, TimeDelta, Utc};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use zack_i18n::{lower, t, tn, worded};
use zack_proto::access::{self, Receiver, Thing, What};
use zack_proto::{Id, Level};

/// Narrower than this the ways are a list and nothing is drawn.
pub const NARROW: f32 = 730.0;
/// Under the table head.
pub const TOP: f32 = 42.0;
/// What the legend takes at the bottom.
pub const LEGEND: f32 = 54.0;
const TALL: f32 = 52.0;
/// Rows closer than this cannot be read, so quiet points fold.
const LEAST: f32 = 22.0;
/// From this height on a row has the larger face and a second word.
const ROOMY: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    People,
    Agents,
    Machines,
    Services,
    Folders,
    Visitors,
    Keys,
}
impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::People,
        Kind::Agents,
        Kind::Machines,
        Kind::Services,
        Kind::Folders,
        Kind::Visitors,
        Kind::Keys,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Kind::People => t!("state.people"),
            Kind::Agents => t!("state.agents"),
            Kind::Machines => t!("access.computers"),
            Kind::Services => t!("access.services"),
            Kind::Folders => t!("access.folders"),
            Kind::Visitors => t!("access.visitors"),
            Kind::Keys => t!("access.keys"),
        }
    }
    /// People and agents stand on the left, places on the right.
    pub fn left(self) -> bool {
        matches!(self, Kind::People | Kind::Agents)
    }
    /// The name of a point of this kind, which nothing else on the map has.
    pub fn of(self, id: &str) -> String {
        let kind = match self {
            Kind::People | Kind::Agents => "who",
            Kind::Machines => "machine",
            Kind::Services => "service",
            Kind::Folders => "folder",
            Kind::Visitors => "visitor",
            Kind::Keys => "keys",
        };
        format!("{kind}:{id}")
    }
}

/// Something with a place of its own on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub id: String,
    /// The same thing as the rest of the app calls it.
    pub what: String,
    pub name: String,
    pub kind: Kind,
    /// The computer an agent is on.
    pub at: String,
    /// How many agents are on this machine.
    pub agents: usize,
    /// What it does as far as anybody knows. Whoever gave no sign for long does nothing here.
    pub state: AgentState,
    /// Who may use it where no line can say so, because nobody here knows who they are.
    pub also: String,
}
/// Where a way goes behind the gate.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// To a place.
    To(String),
    /// Back to somebody on the left.
    Back(String),
    /// Nobody can say yet.
    Open,
}
impl End {
    pub fn spot(&self) -> Option<&str> {
        match self {
            End::To(id) | End::Back(id) => Some(id),
            End::Open => None,
        }
    }
}
/// What stands in the third column.
#[derive(Clone, Debug, PartialEq)]
pub enum Gate {
    /// Nothing stops here.
    Free,
    /// Open for so many minutes, of so many.
    Open { left: i64, of: i64 },
    /// A question that somebody has to answer first.
    Ask { id: String, who: String, mine: bool },
}
/// Something that is on its way.
#[derive(Clone, Debug, PartialEq)]
pub struct Road {
    pub id: String,
    pub from: String,
    pub end: End,
    /// The other places one question is about.
    pub also: Vec<String>,
    pub gate: Gate,
    /// Empty where the work has none that you may see.
    pub issue: String,
    pub title: String,
    pub bead: Option<Bead>,
    /// The newest thing that happened on it.
    pub last: Option<DateTime<Utc>>,
    /// Its session gave the last sign then, too long ago to say that it still works.
    pub silent: Option<DateTime<Utc>>,
}
impl Road {
    /// Somebody may use a thing here. The page Access has it as a line of its own.
    pub fn given(&self) -> bool {
        self.id.starts_with("way:")
    }
    pub fn waits(&self) -> bool {
        matches!(self.gate, Gate::Ask { .. })
    }
    /// Everything it leads to.
    pub fn places(&self) -> impl Iterator<Item = &str> {
        self.end
            .spot()
            .into_iter()
            .chain(self.also.iter().map(|x| &**x))
    }
    /// When the words on it will be others, or it ends.
    fn until(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let said = [self.last, self.silent].into_iter().flatten();
        said.map(|at| older(now, at)).min()
    }
}

/// The workspace, with what every point and way asks for looked up once.
pub struct Look<'a> {
    db: &'a Db,
    now: DateTime<Utc>,
    people: HashMap<&'a str, &'a Who>,
    agents: HashMap<&'a str, Vec<&'a Agent>>,
    /// The agents on each computer, by its owner and the name it has with them.
    machines: HashMap<(&'a str, &'a str), HashSet<&'a str>>,
    /// The names that more than one of your computers has.
    twice: HashSet<&'a str>,
    /// Everybody by the name the server has for them.
    remote: HashMap<&'a str, &'a str>,
}
impl<'a> Look<'a> {
    fn new(db: &'a Db) -> Self {
        let mut agents: HashMap<&str, Vec<&Agent>> = HashMap::new();
        let mut machines: HashMap<(&str, &str), HashSet<&str>> = HashMap::new();
        let people: HashMap<&str, &Who> = db.who.iter().map(|w| (&*w.id, w)).collect();
        for a in db.agents.iter() {
            agents.entry(&a.id).or_default().push(a);
            let owner = people.get(&*a.id).map_or("", |w| &*w.boss);
            let there = machines.entry((owner, &a.machine)).or_default();
            there.insert(&a.id);
        }
        Self {
            db,
            now: db.now(),
            people,
            agents,
            machines,
            twice: HashSet::new(),
            remote: db
                .who
                .iter()
                .filter_map(|w| Some((&*w.remote.as_ref()?.id, &*w.id)))
                .collect(),
        }
    }
    /// The point of a computer. Two people can each have one of the same name.
    fn machine(&self, owner: &str, name: &str) -> String {
        Kind::Machines.of(&match owner == self.db.me || owner.is_empty() {
            true => name.into(),
            false => format!("{name}@{owner}"),
        })
    }
    /// The point of the computer an agent is on.
    fn under(&self, agent: &Agent) -> String {
        let owner = self.people.get(&*agent.id).map_or("", |w| &*w.boss);
        self.machine(owner, &agent.machine)
    }
    /// Whoever a way is for, as far as they have a place here.
    fn receivers(&self, to: &Receiver) -> Vec<&'a str> {
        let one = |id: &Id, name: &str| {
            let known = self.remote.get(&*id.to_string()).copied();
            // The sample workspace has no server that could have named anybody.
            let named = || {
                let mut all = self.db.who.iter().filter(|_| self.remote.is_empty());
                all.find(|w| w.name == name).map(|w| &*w.id)
            };
            known.or_else(named).into_iter().collect()
        };
        match to {
            Receiver::Everyone | Receiver::Members => {
                let all = self.db.who.iter().filter(|w| w.human && !w.gone);
                all.map(|w| &*w.id).collect()
            }
            // Your own agents have their line to the computer they are on.
            Receiver::Owners | Receiver::Admins | Receiver::Agents => vec![],
            Receiver::Person { me: true, .. } => vec![&*self.db.me],
            Receiver::Person { id, name, .. } | Receiver::Agent { id, name, .. } => one(id, name),
        }
    }
    /// The last sign of a session, where it is too old to go by.
    fn silent(&self, seen: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
        seen.filter(|at| self.now - at >= SIGN)
    }
}
/// Whatever has a place on the map says so here. A new kind of thing adds rows and no drawing.
pub trait Point {
    fn spot(&self, l: &Look) -> Option<Spot>;
}
/// Whatever is on its way between two points. `None` where one end is not to be seen.
pub trait Way {
    fn road(&self, l: &Look) -> Option<Road>;
}

impl Point for Who {
    fn spot(&self, l: &Look) -> Option<Spot> {
        // One agent can have several sessions. The one that does the most speaks for it.
        let state = |a: &Agent| match l.silent(a.seen) {
            Some(_) => AgentState::Idle,
            None => a.state,
        };
        let rank = |a: &&&Agent| match state(a) {
            AgentState::Waiting => 3,
            AgentState::Working => 2,
            AgentState::HandingOff => 1,
            AgentState::Idle | AgentState::Unknown => 0,
        };
        let agent = l.agents.get(&*self.id);
        let agent = agent.and_then(|all| all.iter().max_by_key(rank));
        (self.human || agent.is_some()).then(|| {
            let kind = if self.human {
                Kind::People
            } else {
                Kind::Agents
            };
            Spot {
                id: kind.of(&self.id),
                what: self.id.clone(),
                name: self.name.clone(),
                kind,
                at: agent
                    .map(|a| a.machine.clone())
                    .filter(|m| known(m))
                    .unwrap_or_default(),
                agents: 0,
                state: agent.map_or(AgentState::Idle, |a| state(a)),
                also: String::new(),
            }
        })
    }
}
/// The server does not know every computer by name.
fn known(machine: &str) -> bool {
    !machine.is_empty() && machine != "Unknown"
}
/// Its owner, and the name it has with their agents.
struct Machine<'a>(&'a str, &'a str);
impl Point for Machine<'_> {
    fn spot(&self, l: &Look) -> Option<Spot> {
        let Self(owner, name) = self;
        let twice = l.machines.keys().any(|m| m.1 == *name && m.0 != *owner);
        let whose = l.people.get(owner).filter(|_| twice);
        known(name).then(|| Spot {
            id: l.machine(owner, name),
            what: name.to_string(),
            name: match whose {
                Some(who) => format!("{name} · {}", who.name),
                None => name.to_string(),
            },
            kind: Kind::Machines,
            at: String::new(),
            agents: l.machines.get(&(*owner, *name)).map_or(0, HashSet::len),
            state: AgentState::Idle,
            also: String::new(),
        })
    }
}
impl Point for Collection {
    fn spot(&self, _: &Look) -> Option<Spot> {
        Some(Spot {
            id: Kind::Keys.of(&self.name),
            what: self.name.clone(),
            name: self.name.clone(),
            kind: Kind::Keys,
            at: String::new(),
            agents: 0,
            state: AgentState::Idle,
            also: String::new(),
        })
    }
}

/// The point of a thing. A computer of yours stands under the name its agents have for it, and is one
/// point with them. Where two have the same name nobody can say whose agents they are.
fn place(t: &Thing, l: &Look) -> (Kind, String) {
    let id = t.id.to_string();
    let kind = match t.kind {
        What::Machine | What::Screen => {
            let name = label(t);
            return match l.twice.contains(name) {
                true => (Kind::Machines, Kind::Machines.of(&id)),
                false => (Kind::Machines, l.machine(&l.db.me, name)),
            };
        }
        What::Service => Kind::Services,
        What::Shelf => Kind::Folders,
        What::Visit => Kind::Visitors,
        What::Key => Kind::Keys,
    };
    (kind, kind.of(&id))
}
/// What a computer is called by its agents, or else by its owner.
fn label(t: &Thing) -> &str {
    let named = t.at.as_deref().filter(|m| known(m));
    named.unwrap_or(&t.name)
}
impl Point for Thing {
    fn spot(&self, l: &Look) -> Option<Spot> {
        let (kind, id) = place(self, l);
        // Whoever may only ask cannot use it yet.
        let ways = self.open(l.now).filter(|w| w.level > Level::Ask);
        let groups = ways.filter_map(|w| match w.to {
            Receiver::Owners | Receiver::Admins => Some(lower(&worded(&w.to.words()))),
            _ => None,
        });
        let groups: BTreeSet<String> = groups.collect();
        Some(Spot {
            name: match kind {
                Kind::Machines if !l.twice.contains(label(self)) => label(self).into(),
                _ if self.name.is_empty() => worded(self.title()).into(),
                _ => self.name.clone(),
            },
            id,
            what: self.id.to_string(),
            kind,
            at: String::new(),
            agents: 0,
            state: AgentState::Idle,
            also: groups.into_iter().collect::<Vec<_>>().join(", "),
        })
    }
}
/// That somebody may use a thing. On its way is only what ends by itself or was used lately: the rest
/// is a quiet line.
struct Given<'a>(&'a Thing, &'a access::Way, &'a str);
impl Given<'_> {
    /// Used this long ago it is quiet again.
    const LATELY: TimeDelta = TimeDelta::hours(1);
    fn left(way: &access::Way, now: DateTime<Utc>) -> Option<i64> {
        way.until.map(|t| (t - now).num_minutes().max(0))
    }
    /// What the map shows of it changes then at the latest.
    fn next(way: &access::Way, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let used = way.used.map(|at| at + Self::LATELY).filter(|t| *t > now);
        let until = way.until.filter(|t| *t > now);
        let minute = until.map(|t| t - TimeDelta::minutes((t - now).num_minutes()));
        used.into_iter().chain(minute).min()
    }
}
/// When the first of these ways says something else, or ends.
pub fn turns(things: &[Thing], now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let ways = things.iter().flat_map(|t| t.open(now));
    ways.filter_map(|way| Given::next(way, now)).min()
}
impl Way for Given<'_> {
    fn road(&self, l: &Look) -> Option<Road> {
        let Self(thing, way, from) = self;
        let used = way.used.filter(|at| l.now - *at < Self::LATELY);
        let gate = match way.until {
            Some(until) => Gate::Open {
                left: Self::left(way, l.now)?,
                of: (until - way.since).num_minutes().max(1),
            },
            None => Gate::Free,
        };
        if way.until.is_none() && used.is_none() {
            return None;
        }
        let on = way.issue.map(|n| format!("Z-{n}")).unwrap_or_default();
        let (issue, _, bead) = work(l.db, &on);
        let person = l.people.get(&**from).is_some_and(|w| w.human);
        Some(Road {
            id: format!("way:{}:{from}", way.id),
            from: if person { Kind::People } else { Kind::Agents }.of(from),
            end: End::To(place(thing, l).1),
            also: vec![],
            gate,
            issue,
            title: match (&way.part, thing.kind) {
                (Some(part), _) => part.clone(),
                (_, What::Visit) => worded(thing.says()).into(),
                _ => worded(thing.may(way.level)).into(),
            },
            bead,
            last: way.used,
            silent: None,
        })
    }
}

/// Number, title and colour of the work a way is for.
fn work(db: &Db, issue: &str) -> (String, String, Option<Bead>) {
    let Some(i) = db.issue(issue).filter(|_| !issue.is_empty()) else {
        return Default::default();
    };
    let bead = db.project(&i.project).map(|p| p.bead);
    (i.id.clone(), i.title.clone(), bead)
}
impl Way for Agent {
    fn road(&self, l: &Look) -> Option<Road> {
        let db = l.db;
        if self.state == AgentState::Idle || !known(&self.machine) {
            return None;
        }
        let (issue, title, bead) = work(db, &self.on);
        if issue.is_empty() {
            return None;
        }
        // While its question or its handover stands here, that is where the work is.
        let asks = db.inbox.iter().chain(&db.elsewhere);
        let mut asks = asks.filter(|a| gated(a));
        let asked = asks.any(|a| a.issue == self.on && (a.from == self.id || a.to == self.id));
        let handed = |h: &Handed| h.issue == self.on && (h.from == self.id || h.to == self.id);
        (!asked && !db.handed.iter().any(handed)).then(|| Road {
            id: format!("work:{}:{}:{issue}", self.id, self.machine),
            from: Kind::Agents.of(&self.id),
            end: End::To(l.under(self)),
            also: vec![],
            gate: Gate::Free,
            issue,
            title,
            bead,
            last: self.moved,
            silent: l.silent(self.seen),
        })
    }
}
/// A question somebody has to answer before it goes on. The other cards are work for you and no way.
fn gated(a: &Ask) -> bool {
    !a.kind.about_zack() && !matches!(a.kind, AskKind::Notice | AskKind::Backlog)
}
impl Way for Ask {
    fn road(&self, l: &Look) -> Option<Road> {
        let db = l.db;
        if !gated(self) {
            return None;
        }
        let (issue, title, bead) = work(db, &self.issue);
        let mut also = vec![];
        let end = match self.kind {
            AskKind::Handoff if !self.to.is_empty() => End::Back(Kind::Agents.of(&self.to)),
            AskKind::Keys => {
                // Each key says which collection it is from.
                let asked = self.keys.iter().filter_map(|k| k.name.split_once('/'));
                let from: BTreeSet<&str> = asked.map(|k| k.0).collect();
                let place = |slug| db.vault.iter().find(|c| c.is(slug));
                let mut all = from.into_iter().filter_map(place);
                let first = all.next().map(|c| Kind::Keys.of(&c.name));
                also.extend(all.map(|c| Kind::Keys.of(&c.name)));
                first.map_or(End::Open, End::To)
            }
            _ => End::Open,
        };
        let decides = l.people.get(&*self.asked).map_or(&*self.asked, |w| &w.name);
        Some(Road {
            id: format!("ask:{}", self.id),
            from: Kind::Agents.of(&self.from),
            end,
            also,
            gate: Gate::Ask {
                id: self.id.clone(),
                who: decides.into(),
                mine: self.asked == db.me,
            },
            title: if issue.is_empty() {
                self.q.clone()
            } else {
                title
            },
            issue,
            bead,
            last: None,
            silent: None,
        })
    }
}
impl Way for Handed {
    fn road(&self, l: &Look) -> Option<Road> {
        let (issue, title, bead) = work(l.db, &self.issue);
        (!issue.is_empty()).then(|| Road {
            id: format!("handed:{}", self.id),
            from: Kind::Agents.of(&self.from),
            end: End::Back(Kind::Agents.of(&self.to)),
            also: vec![],
            gate: Gate::Free,
            issue,
            title,
            bead,
            last: self.at,
            silent: l.silent(self.seen),
        })
    }
}
/// Every key one agent has from one collection right now, and the grants they came with.
#[derive(Default)]
struct Keys<'a> {
    from: &'a str,
    names: BTreeSet<&'a str>,
    leases: Vec<&'a Lease>,
}
impl Way for Keys<'_> {
    fn road(&self, l: &Look) -> Option<Road> {
        // The ring tells how long the last of them stays open.
        let longest = self.leases.iter().max_by_key(|x| x.left(l.now))?;
        // Work of its own only where all of them were given for the same.
        let mut others = self.leases.iter().filter(|x| x.issue != longest.issue);
        let on = others.next().map_or(&*longest.issue, |_| "");
        let (issue, _, bead) = work(l.db, on);
        Some(Road {
            id: format!("keys:{}:{}", longest.who, self.from),
            from: Kind::Agents.of(&longest.who),
            end: End::To(Kind::Keys.of(self.from)),
            also: vec![],
            gate: Gate::Open {
                left: longest.left(l.now),
                // Without the answer that gave it the ring is the dial of an hour.
                of: longest.given.unwrap_or(60).max(1),
            },
            issue,
            title: match self.names.first() {
                Some(one) if self.names.len() == 1 => one.to_string(),
                _ => tn!("agents.keys", self.names.len()),
            },
            bead,
            last: self.leases.iter().filter_map(|x| x.used).max(),
            silent: None,
        })
    }
}

/// Everything the map shows, in a fixed order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub spots: Vec<Spot>,
    pub roads: Vec<Road>,
    /// Who may go where, or belongs there, while nothing moves. Both ends by their place in `spots`.
    pub quiet: Vec<[usize; 2]>,
    /// Until then all of it stays as it is, if nothing comes in.
    pub until: Option<DateTime<Utc>>,
    /// Where each point stands in `spots`.
    index: HashMap<String, usize>,
    /// Of every point: whether something moves there, and all it has a line to.
    busy: Vec<bool>,
    beside: Vec<Vec<usize>>,
}
impl World {
    pub fn of(db: &Db, things: &[Thing]) -> Self {
        let mut l = Look::new(db);
        let machines = things.iter().filter(|t| t.kind == What::Machine);
        let mut names = HashSet::new();
        let again = machines.map(label).filter(|name| !names.insert(*name));
        l.twice = again.collect();
        // The open keys have a place of their own, at the collections they are from.
        let there = |t: &&Thing| t.kind != What::Key && !t.over(l.now);
        let things: Vec<&Thing> = things.iter().filter(there).collect();
        let mut w = Self::default();
        w.points(&l, db.who.iter().filter(|p| !p.gone));
        let mut machines: Vec<(&str, &str)> = l.machines.keys().copied().collect();
        machines.sort_by_key(|m| (m.1.to_lowercase(), m.1, m.0));
        let machines: Vec<_> = machines.into_iter().map(|m| Machine(m.0, m.1)).collect();
        w.points(&l, machines.iter());
        w.points(&l, things.iter().copied());
        w.points(&l, db.vault.iter());
        w.spots.sort_by_key(|s| s.kind);
        let ids = w.spots.iter().enumerate();
        w.index = ids.map(|(n, s)| (s.id.clone(), n)).collect();

        w.ways(&l, db.agents.iter());
        w.ways(&l, db.handed.iter());
        w.ways(&l, db.inbox.iter().chain(&db.elsewhere));
        let mut keys: BTreeMap<(&str, &str), Keys> = BTreeMap::new();
        let open = db.leases.iter().filter(|x| x.open(l.now));
        // One grant can be for several collections. It stays one, and each has its own keys of it.
        for (lease, (from, name)) in open.flat_map(|x| x.keys(db).into_iter().map(move |k| (x, k)))
        {
            let k = keys.entry((&lease.who, from)).or_default();
            k.from = from;
            k.names.insert(name);
            if k.leases.last().is_none_or(|x| x.id != lease.id) {
                k.leases.push(lease);
            }
        }
        w.ways(&l, keys.values());

        let look = &l;
        // Nobody opened the link yet, so nothing comes through it.
        let there = things.iter().copied();
        let there = there.filter(|t| t.state != access::Stands::Waiting);
        let given = there.flat_map(|t| {
            // To ask for something is no way to use it.
            let ways = t.open(look.now).filter(|way| way.level > Level::Ask);
            ways.flat_map(move |way| {
                let to = look.receivers(&way.to).into_iter();
                to.map(move |who| Given(t, way, who))
            })
        });
        let given: Vec<Given> = given.collect();
        // What everybody may do is no news of one of them.
        let own = |g: &&Given| matches!(g.1.to, Receiver::Person { .. } | Receiver::Agent { .. });
        w.ways(&l, given.iter().filter(own));

        w.lay(&l, &given);
        let ends = db.leases.iter().filter_map(|x| x.next(l.now));
        let fresh = |at: DateTime<Utc>| Some(at + SIGN).filter(|t| *t > l.now);
        let active = db.agents.iter().filter(|a| a.state != AgentState::Idle);
        let signs = active.filter_map(|a| a.seen);
        let signs = signs.chain(db.handed.iter().filter_map(|h| h.seen));
        let words = w.roads.iter().filter_map(|r| r.until(l.now));
        let turns = ends
            .chain(signs.filter_map(fresh))
            .chain(words)
            // Also of those without a line: a group stands there in words, and an invitation goes.
            .chain(
                things
                    .iter()
                    .filter_map(|t| turns(std::slice::from_ref(*t), l.now)),
            );
        w.until = turns.min();
        w
    }
    /// The quiet lines, and who has a line to whom.
    fn lay(&mut self, l: &Look, given: &[Given]) {
        let mut who: HashMap<&str, usize> = HashMap::new();
        let mut keys: HashMap<&str, usize> = HashMap::new();
        for (n, s) in self.spots.iter().enumerate() {
            let kind = match s.kind {
                Kind::People | Kind::Agents => &mut who,
                Kind::Keys => &mut keys,
                Kind::Machines | Kind::Services | Kind::Folders | Kind::Visitors => continue,
            };
            kind.insert(&s.what, n);
        }
        let mut quiet = vec![];
        for a in l.db.agents.iter() {
            let to = self.index.get(&l.under(a));
            quiet.push((who.get(&*a.id), to));
            let boss = l.people.get(&*a.id).and_then(|w| who.get(&*w.boss));
            quiet.push((boss, to));
        }
        for c in l.db.vault.iter() {
            let to = keys.get(&*c.name);
            quiet.extend(c.open_to.iter().map(|p| (who.get(&**p), to)));
        }
        for Given(thing, _, from) in given {
            quiet.push((who.get(from), self.index.get(&place(thing, l).1)));
        }
        let quiet = quiet.into_iter().filter_map(|(a, b)| Some([*a?, *b?]));
        let quiet: Vec<[usize; 2]> = quiet.collect();

        self.busy = vec![false; self.spots.len()];
        self.beside = vec![vec![]; self.spots.len()];
        let mut seen = HashSet::new();
        for r in &self.roads {
            let from = self.index[&r.from];
            self.busy[from] = true;
            for to in r.places().map(|id| self.index[id]) {
                self.busy[to] = true;
                if seen.insert([from, to]) {
                    self.beside[from].push(to);
                    self.beside[to].push(from);
                }
            }
        }
        for [a, b] in quiet {
            if seen.insert([a, b]) {
                self.beside[a].push(b);
                self.beside[b].push(a);
                self.quiet.push([a, b]);
            }
        }
        for all in &mut self.beside {
            all.sort_unstable();
            all.dedup();
        }
    }
    fn points<'a, P: Point + 'a>(&mut self, l: &Look, all: impl Iterator<Item = &'a P>) {
        for spot in all.filter_map(|p| p.spot(l)) {
            if self.index.insert(spot.id.clone(), 0).is_none() {
                self.spots.push(spot);
            }
        }
    }
    fn ways<'a, W: Way + 'a>(&mut self, l: &Look, all: impl Iterator<Item = &'a W>) {
        for mut road in all.filter_map(|w| w.road(l)) {
            let there = |id: &str| self.index.contains_key(id);
            let ends = road.end.spot().is_none_or(there);
            let twice = self.roads.iter().any(|r| r.id == road.id);
            road.also.retain(|id| there(id));
            if !twice && there(&road.from) && ends {
                self.roads.push(road);
            }
        }
    }
    pub fn spot(&self, id: &str) -> Option<&Spot> {
        self.index.get(id).map(|n| &self.spots[*n])
    }
    pub fn road(&self, id: &str) -> Option<&Road> {
        self.roads.iter().find(|r| r.id == id)
    }
    /// Everything this point has a line to, quiet or not.
    pub fn beside(&self, spot: &str) -> impl Iterator<Item = &Spot> {
        let all = self.index.get(spot).map(|n| &self.beside[*n]);
        all.into_iter().flatten().map(|n| &self.spots[*n])
    }
    /// How many roads move, and how many wait for you.
    pub fn count(&self) -> (usize, usize) {
        let moves = |r: &&Road| !r.waits() && r.silent.is_none();
        let mine = |r: &&Road| matches!(r.gate, Gate::Ask { mine: true, .. });
        (
            self.roads.iter().filter(moves).count(),
            self.roads.iter().filter(mine).count(),
        )
    }
    /// The question this road waits for, or the first that waits for you.
    pub fn first_ask(&self) -> Option<&str> {
        self.roads.iter().find_map(|r| match &r.gate {
            Gate::Ask { id, mine: true, .. } => Some(&**id),
            _ => None,
        })
    }
    pub fn busy(&self, spot: &str) -> bool {
        self.index.get(spot).is_some_and(|n| self.busy[*n])
    }
    /// How many points of this kind nothing moves at.
    fn calm(&self, kind: Kind) -> usize {
        let all = self.spots.iter().zip(&self.busy);
        all.filter(|(s, busy)| s.kind == kind && !**busy).count()
    }
    /// How many lines this kind takes, its title among them. A kind without anything has none.
    fn lines(&self, kind: Kind, folded: bool) -> usize {
        match self.spots.iter().filter(|s| s.kind == kind).count() {
            0 => 0,
            n if folded => 2 + n - self.calm(kind),
            n => 1 + n,
        }
    }
}
/// "now", then minutes, hours and days. Nothing on the map counts seconds: it would draw each second.
pub fn age(now: DateTime<Utc>, at: DateTime<Utc>) -> String {
    match (now - at).num_minutes() {
        ..1 => "now".into(),
        m @ 1..60 => format!("{m}m"),
        m @ 60..1440 => format!("{}h", m / 60),
        m => format!("{}d", m / 1440),
    }
}

/// When [`age`] says something else.
fn older(now: DateTime<Utc>, at: DateTime<Utc>) -> DateTime<Utc> {
    let step = match (now - at).num_minutes() {
        ..60 => TimeDelta::minutes(1),
        60..1440 => TimeDelta::hours(1),
        _ => TimeDelta::days(1),
    };
    let past = (now - at).num_seconds().max(0) / step.num_seconds();
    at + step * (past as i32 + 1)
}

/// Where the columns stand in a panel of this width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cols {
    /// The left names begin, and their ways begin.
    pub l0: f32,
    pub lp: f32,
    /// The straight part, with the line for decisions in it.
    pub c0: f32,
    pub gate: f32,
    pub c1: f32,
    /// The ways end, and the right names stand between these.
    pub rp: f32,
    pub r0: f32,
    pub r1: f32,
}
impl Cols {
    fn new(w: f32) -> Self {
        let k = ((w - NARROW) / (1210.0 - NARROW)).clamp(0.0, 1.0);
        let by = |narrow: f32, wide: f32| (narrow + (wide - narrow) * k).round();
        let r0 = w - by(150.0, 230.0);
        let rp = r0 - 16.0;
        let c1 = rp - by(60.0, 138.0);
        let lp = by(180.0, 270.0);
        Self {
            l0: 16.0,
            lp,
            c0: lp + by(60.0, 134.0),
            gate: c1 - by(54.0, 70.0),
            c1,
            rp,
            r0,
            r1: w - 16.0,
        }
    }
}
/// One line of a column.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub y: f32,
    pub what: Row,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Title(Kind, usize),
    Spot(String),
    /// So many quiet points of one kind in one line.
    Folded(Kind, usize),
    /// The title of a kind that would fold, had nobody unfolded it.
    Unfolded(Kind, usize),
}
/// A drawn line and how long it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub d: String,
    pub len: f32,
    at: [f32; 2],
}
impl Path {
    fn from(x: f32, y: f32) -> Self {
        Self {
            d: format!("M{x:.2} {y:.2}"),
            len: 0.0,
            at: [x, y],
        }
    }
    fn far(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] - b[0]).hypot(a[1] - b[1])
    }
    fn line(mut self, x: f32, y: f32) -> Self {
        self.d += &format!("L{x:.2} {y:.2}");
        self.len += Self::far(self.at, [x, y]);
        self.at = [x, y];
        self
    }
    fn cubic(mut self, a: [f32; 2], b: [f32; 2], to: [f32; 2]) -> Self {
        self.d += &format!(
            "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
            a[0], a[1], b[0], b[1], to[0], to[1]
        );
        let (from, mut last) = (self.at, self.at);
        for n in 1..=24 {
            let t = n as f32 / 24.0;
            let u = 1.0 - t;
            let at = |i: usize| {
                u * u * u * from[i]
                    + 3.0 * u * u * t * a[i]
                    + 3.0 * u * t * t * b[i]
                    + t * t * t * to[i]
            };
            let next = [at(0), at(1)];
            self.len += Self::far(last, next);
            last = next;
        }
        self.at = to;
        self
    }
    /// Leaves level and arrives level.
    fn sway(self, x: f32, y: f32) -> Self {
        let from = self.at;
        let mid = (from[0] + x) / 2.0;
        self.cubic([mid, from[1]], [mid, y], [x, y])
    }
    /// A quarter of a circle to `to`, that leaves along x or along y.
    fn corner(self, to: [f32; 2], level: bool) -> Self {
        const K: f32 = 0.5523;
        let from = self.at;
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let (a, b) = if level {
            ([from[0] + dx * K, from[1]], [to[0], to[1] - dy * K])
        } else {
            ([from[0], from[1] + dy * K], [to[0] - dx * K, to[1]])
        };
        self.cubic(a, b, to)
    }
}
/// A road and where it lies.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub road: String,
    pub y: f32,
    /// The ends, `[x, y]`.
    pub from: [f32; 2],
    pub to: Option<[f32; 2]>,
    /// What is travelled: all of it, or up to the gate.
    pub path: Path,
    /// Behind a question nothing went yet. One for each place it is about, and where it ends.
    pub beyond: Vec<(Path, [f32; 2])>,
    pub back: bool,
}
/// A quiet line and its two ends, by their place in [`World::spots`].
#[derive(Clone, Debug, PartialEq)]
pub struct Fibre {
    pub ends: [usize; 2],
    pub d: String,
}
/// Everything with its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub x: Cols,
    /// Height of one line, and of all there is.
    pub row: f32,
    pub height: f32,
    pub lines: [Vec<Line>; 2],
    pub lanes: Vec<Lane>,
    pub fibres: Vec<Fibre>,
    /// The line for decisions, from here to here. Not where nothing is on its way or could be.
    pub gate: Option<[f32; 2]>,
}
impl Plan {
    pub fn dense(&self) -> bool {
        self.row < ROOMY
    }
    /// `size` is the panel under its header, `open` keeps quiet points unfolded.
    pub fn new(w: &World, size: [f32; 2], open: bool) -> Self {
        let x = Cols::new(size[0]);
        let room = (size[1] - LEGEND - TOP).max(LEAST);
        let would = [true, false].map(|left| fold(w, left, room));
        let folds = if open {
            Default::default()
        } else {
            would.clone()
        };
        let count = |n: usize| {
            let kinds = Kind::ALL.into_iter().filter(|k| k.left() == (n == 0));
            kinds
                .map(|k| w.lines(k, folds[n].contains(&k)))
                .sum::<usize>()
        };
        let most = count(0).max(count(1)).max(1) as f32;
        let row = ((room / most * 2.0).floor() / 2.0).clamp(LEAST, TALL);
        // The line of every point, and how high it stands. Points that share a line share their ways.
        let mut at = vec![(0, TOP); w.spots.len()];
        let mut group = |left: bool| {
            let mut all: Vec<Line> = vec![];
            for k in Kind::ALL.into_iter().filter(|k| k.left() == left) {
                let spots = || (0..w.spots.len()).filter(|n| w.spots[*n].kind == k);
                let n = spots().count();
                if n == 0 {
                    continue;
                }
                let folded = folds[usize::from(!left)].contains(&k);
                let mut line = |what: Row| {
                    let here = (all.len(), TOP + row * (all.len() as f32 + 0.5));
                    all.push(Line { y: here.1, what });
                    here
                };
                line(match open && would[usize::from(!left)].contains(&k) {
                    true => Row::Unfolded(k, n),
                    false => Row::Title(k, n),
                });
                let (shown, hidden): (Vec<usize>, Vec<usize>) =
                    spots().partition(|n| !folded || w.busy[*n]);
                for n in shown {
                    at[n] = line(Row::Spot(w.spots[n].id.clone()));
                }
                // The ways of what is folded end at the line that stands for them.
                if !hidden.is_empty() {
                    let here = line(Row::Folded(k, hidden.len()));
                    hidden.into_iter().for_each(|n| at[n] = here);
                }
            }
            all
        };
        let lines = [group(true), group(false)];
        let end = TOP + row * lines[0].len().max(lines[1].len()) as f32;

        let y = |id: &str| w.index.get(id).map_or(TOP, |n| at[*n].1);
        let many = w.spots.len() > 40;
        let mid = |r: &Road| (y(&r.from) + r.end.spot().map_or(y(&r.from), y)) / 2.0;
        let mut roads: Vec<&Road> = w.roads.iter().collect();
        roads.sort_by(|a, b| mid(a).total_cmp(&mid(b)));
        let mut drawn = HashSet::new();
        let mut quiet: Vec<(f32, f32, [usize; 2])> = vec![];
        for [a, b] in w.quiet.iter().copied() {
            if drawn.insert((at[a].0, at[b].0)) {
                quiet.push((at[a].1, at[b].1, [a, b]));
            }
        }
        quiet.sort_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));

        let (pitch, turn) = if many { (25.0, 33.0) } else { (36.0, 44.0) };
        let step = |r: &Road| {
            if matches!(r.end, End::Back(_)) {
                turn
            } else {
                pitch
            }
        };
        let thin = f32::min(
            if many { 2.0 } else { 5.0 },
            240.0 / quiet.len().max(1) as f32,
        );
        let tall: f32 = roads.iter().map(|r| step(r)).sum();
        let full = tall + quiet.len() as f32 * thin + 34.0;
        let middle = (TOP + end) / 2.0 + if many { 0.0 } else { 8.0 };
        let start = (middle - full / 2.0).max(TOP + 12.0);
        let mut at_y = start;
        let mut fibres = vec![];
        let mut fibre = |q: &(f32, f32, [usize; 2]), at_y: &mut f32| {
            let path = Path::from(x.lp, q.0)
                .sway(x.c0, *at_y)
                .line(x.c1, *at_y)
                .sway(x.rp, q.1);
            fibres.push(Fibre {
                ends: q.2,
                d: path.d,
            });
            *at_y += thin;
        };
        let (above, below): (Vec<_>, Vec<_>) =
            quiet.iter().partition(|q| (q.0 + q.1) / 2.0 < middle);
        above.into_iter().for_each(|q| fibre(q, &mut at_y));
        // The words of a road stand on it.
        at_y += 10.0 + if roads.is_empty() { 0.0 } else { 14.0 };
        let mut lanes = vec![];
        for r in roads {
            lanes.push(lane(r, &x, at_y, &y));
            at_y += step(r);
        }
        if !lanes.is_empty() {
            at_y += 14.0 - pitch + 12.0;
        }
        below.into_iter().for_each(|q| fibre(q, &mut at_y));
        let gate = (!fibres.is_empty() || !lanes.is_empty()).then_some([start - 8.0, at_y + 5.0]);
        Self {
            x,
            row,
            height: end.max(at_y + 12.0),
            lines,
            lanes,
            fibres,
            gate,
        }
    }
    /// Where the arrow keys go from here: along a column, or to the nearest thing beside it.
    pub fn next(&self, from: Option<&str>, [dx, dy]: [i32; 2]) -> Option<String> {
        let line = |l: &Line| match &l.what {
            Row::Spot(id) => Some((l.y, id.clone())),
            Row::Folded(k, _) | Row::Unfolded(k, _) => Some((l.y, folded(*k))),
            Row::Title(..) => None,
        };
        let columns = [
            self.lines[0].iter().filter_map(line).collect::<Vec<_>>(),
            self.lanes.iter().map(|l| (l.y, l.road.clone())).collect(),
            self.lines[1].iter().filter_map(line).collect(),
        ];
        let found = from.and_then(|from| {
            let mut all = columns.iter().enumerate();
            all.find_map(|(c, l)| Some((c, l.iter().position(|x| x.1 == from)?)))
        });
        let Some((c, n)) = found else {
            let first = columns.iter().find_map(|c| c.first());
            return first.map(|x| x.1.clone());
        };
        if dy != 0 {
            let to = (n as i32 + dy).clamp(0, columns[c].len() as i32 - 1);
            return Some(columns[c][to as usize].1.clone());
        }
        let y = columns[c][n].0;
        let mut to = c as i32 + dx;
        while let Some(col) = usize::try_from(to).ok().and_then(|n| columns.get(n)) {
            let near = col
                .iter()
                .min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs()));
            if let Some(near) = near {
                return Some(near.1.clone());
            }
            to += dx;
        }
        None
    }
}
/// What the line that folds or unfolds the quiet points of one kind is called.
pub fn folded(k: Kind) -> String {
    format!("folded:{}", k.name())
}
/// Folds the kind with the most quiet points first, until the rest fits. What moves never folds.
fn fold(w: &World, left: bool, room: f32) -> HashSet<Kind> {
    let mut folds = HashSet::new();
    let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|k| k.left() == left).collect();
    loop {
        let all: usize = kinds.iter().map(|k| w.lines(*k, folds.contains(k))).sum();
        if all as f32 * LEAST <= room {
            return folds;
        }
        let rest = kinds
            .iter()
            .filter(|k| !folds.contains(*k) && w.calm(**k) > 1);
        let Some(next) = rest.max_by_key(|k| w.calm(**k)) else {
            return folds;
        };
        folds.insert(*next);
    }
}
fn lane(r: &Road, x: &Cols, at: f32, y: &impl Fn(&str) -> f32) -> Lane {
    let from = [x.lp, y(&r.from)];
    let start = Path::from(from[0], from[1]).sway(x.c0, at);
    let (path, beyond, to, back) = match &r.end {
        // It turns at the decision and lies under itself.
        End::Back(id) => {
            let to = [x.lp, y(id)];
            let turn = |p: Path, at: f32| {
                p.corner([x.gate, at + 5.0], true)
                    .corner([x.gate - 5.0, at + 10.0], false)
                    .line(x.c0, at + 10.0)
                    .sway(to[0], to[1])
            };
            if r.waits() {
                let rest = Path::from(x.gate, at + 11.0).line(x.gate, at + 12.0);
                let rest = rest
                    .corner([x.gate - 5.0, at + 17.0], false)
                    .line(x.c0, at + 17.0)
                    .sway(to[0], to[1]);
                (start.line(x.gate, at), vec![(rest, to)], Some(to), true)
            } else {
                (
                    turn(start.line(x.gate - 5.0, at), at),
                    vec![],
                    Some(to),
                    true,
                )
            }
        }
        End::To(id) => {
            let to = [x.rp, y(id)];
            if r.waits() {
                let rest = |id: &str| {
                    let to = [x.rp, y(id)];
                    let rest = Path::from(x.gate + 12.0, at).line(x.c1, at);
                    (rest.sway(to[0], to[1]), to)
                };
                let rest = r.places().map(rest).collect();
                (start.line(x.gate, at), rest, Some(to), false)
            } else {
                let path = start.line(x.c1, at).sway(to[0], to[1]);
                (path, vec![], Some(to), false)
            }
        }
        End::Open => (start.line(x.gate, at), vec![], None, false),
    };
    Lane {
        road: r.id.clone(),
        y: at,
        from,
        to,
        path,
        beyond,
        back,
    }
}
