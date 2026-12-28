//! Who goes where right now: the points and the ways of the map, and where each one stands on it.
//! Nothing here draws, so a test can ask whether two names overlap.
use crate::model::*;
use crate::theme::Bead;
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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
    Keys,
}
impl Kind {
    pub const ALL: [Kind; 4] = [Kind::People, Kind::Agents, Kind::Machines, Kind::Keys];
    pub fn name(self) -> &'static str {
        match self {
            Kind::People => "People",
            Kind::Agents => "Agents",
            Kind::Machines => "Machines",
            Kind::Keys => "Keys",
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
    pub state: AgentState,
}
/// Where a way goes behind the gate.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Through the gate to a place.
    To(String),
    /// Back to somebody on the left.
    Back(String),
    /// Nobody can say yet.
    Gate,
}
impl End {
    pub fn spot(&self) -> Option<&str> {
        match self {
            End::To(id) | End::Back(id) => Some(id),
            End::Gate => None,
        }
    }
}
/// What stands at the gate.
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
    pub gate: Gate,
    /// Empty where the work has none that you may see.
    pub issue: String,
    pub title: String,
    pub bead: Option<Bead>,
    /// The newest thing that happened on it.
    pub last: Option<DateTime<Utc>>,
}
impl Road {
    pub fn waits(&self) -> bool {
        matches!(self.gate, Gate::Ask { .. })
    }
    fn touches(&self, spot: &str) -> bool {
        self.from == spot || self.end.spot() == Some(spot)
    }
}

/// Whatever has a place on the map says so here. A new kind of thing adds rows and no drawing.
pub trait Point {
    fn spot(&self, db: &Db) -> Option<Spot>;
}
/// Whatever is on its way between two points. `None` where one end is not to be seen.
pub trait Way {
    fn road(&self, db: &Db) -> Option<Road>;
}

impl Point for Who {
    fn spot(&self, db: &Db) -> Option<Spot> {
        let agent = db.agents.iter().filter(|a| a.id == self.id);
        // One agent can have several sessions. The one that does the most speaks for it.
        let rank = |a: &&Agent| match a.state {
            AgentState::Waiting => 3,
            AgentState::Working => 2,
            AgentState::HandingOff => 1,
            AgentState::Idle => 0,
        };
        let agent = agent.max_by_key(rank);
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
                state: agent.map_or(AgentState::Idle, |a| a.state),
            }
        })
    }
}
/// The server does not know every computer by name.
fn known(machine: &str) -> bool {
    !machine.is_empty() && machine != "Unknown"
}
struct Machine<'a>(&'a str);
impl Point for Machine<'_> {
    fn spot(&self, db: &Db) -> Option<Spot> {
        let on = db.agents.iter().filter(|a| a.machine == self.0);
        let on: HashSet<&str> = on.map(|a| &*a.id).collect();
        known(self.0).then(|| Spot {
            id: Kind::Machines.of(self.0),
            what: self.0.into(),
            name: self.0.into(),
            kind: Kind::Machines,
            at: String::new(),
            agents: on.len(),
            state: AgentState::Idle,
        })
    }
}
impl Point for Collection {
    fn spot(&self, _: &Db) -> Option<Spot> {
        Some(Spot {
            id: Kind::Keys.of(&self.name),
            what: self.name.clone(),
            name: self.name.clone(),
            kind: Kind::Keys,
            at: String::new(),
            agents: 0,
            state: AgentState::Idle,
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
    fn road(&self, db: &Db) -> Option<Road> {
        if self.state == AgentState::Idle || !known(&self.machine) {
            return None;
        }
        let (issue, title, bead) = work(db, &self.on);
        if issue.is_empty() {
            return None;
        }
        // While its question or its handover stands here, that is where the work is.
        let mut asks = db.inbox.iter().chain(&*db.snoozed).filter(|a| gated(a));
        let asked = asks.any(|a| a.issue == self.on && (a.from == self.id || a.to == self.id));
        let handed = |h: &Handed| h.issue == self.on && (h.from == self.id || h.to == self.id);
        (!asked && !db.handed.iter().any(handed)).then(|| Road {
            id: format!("work:{}:{}:{issue}", self.id, self.machine),
            from: Kind::Agents.of(&self.id),
            end: End::To(Kind::Machines.of(&self.machine)),
            gate: Gate::Free,
            issue,
            title,
            bead,
            last: self.heard,
        })
    }
}
/// A question of an agent stops at the gate. The other cards are work for you and no way.
fn gated(a: &Ask) -> bool {
    !matches!(a.kind, AskKind::Notice | AskKind::Backlog)
}
impl Way for Ask {
    fn road(&self, db: &Db) -> Option<Road> {
        if !gated(self) {
            return None;
        }
        let (issue, title, bead) = work(db, &self.issue);
        let place = |name: &str| {
            let mut all = db.vault.iter();
            all.find(|c| c.name.eq_ignore_ascii_case(name))
                .map(|c| Kind::Keys.of(&c.name))
        };
        let end = match self.kind {
            AskKind::Handoff if !self.to.is_empty() => End::Back(Kind::Agents.of(&self.to)),
            AskKind::Keys => place(&self.collection).map_or(End::Gate, End::To),
            _ => End::Gate,
        };
        let decides = db.name(&self.asked);
        Some(Road {
            id: format!("ask:{}", self.id),
            from: Kind::Agents.of(&self.from),
            end,
            gate: Gate::Ask {
                id: self.id.clone(),
                who: decides.into(),
                // One that was put off waits for nobody right now.
                mine: self.asked == db.me && db.inbox.iter().any(|a| a.id == self.id),
            },
            title: if issue.is_empty() {
                self.q.clone()
            } else {
                title
            },
            issue,
            bead,
            last: None,
        })
    }
}
impl Way for Handed {
    fn road(&self, db: &Db) -> Option<Road> {
        let (issue, title, bead) = work(db, &self.issue);
        (!issue.is_empty()).then(|| Road {
            id: format!("handed:{}", self.id),
            from: Kind::Agents.of(&self.from),
            end: End::Back(Kind::Agents.of(&self.to)),
            gate: Gate::Free,
            issue,
            title,
            bead,
            last: self.at,
        })
    }
}
/// Every key one agent has from one collection right now.
struct Keys<'a>(Vec<&'a Lease>);
impl Way for Keys<'_> {
    fn road(&self, db: &Db) -> Option<Road> {
        let now = db.now();
        // The ring tells how long the last of them stays open.
        let longest = self.0.iter().max_by_key(|l| l.left(now))?;
        let left = longest.left(now);
        let on = db.agents.iter().filter(|a| a.id == longest.who);
        let on = on.map(|a| work(db, &a.on)).find(|w| !w.0.is_empty());
        let (issue, _, bead) = on.unwrap_or_default();
        Some(Road {
            id: format!("keys:{}:{}", longest.who, longest.from),
            from: Kind::Agents.of(&longest.who),
            end: End::To(Kind::Keys.of(&longest.from)),
            gate: Gate::Open {
                left,
                // Without the answer that gave it the ring is the dial of an hour.
                of: longest.given.unwrap_or(60).max(1),
            },
            issue,
            title: {
                // Two grants for the same key are one key.
                let names = self.0.iter().flat_map(|l| l.key.split(", "));
                let names: BTreeSet<&str> = names.collect();
                match names.first() {
                    Some(one) if names.len() == 1 => one.to_string(),
                    _ => format!("{} keys", names.len()),
                }
            },
            bead,
            last: self.0.iter().filter_map(|l| l.used).max(),
        })
    }
}

/// Everything the map shows, in a fixed order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub spots: Vec<Spot>,
    pub roads: Vec<Road>,
    /// Who may go where, or belongs there, while nothing moves.
    pub quiet: Vec<(String, String)>,
}
impl World {
    pub fn of(db: &Db) -> Self {
        let mut w = Self::default();
        w.points(db, db.who.iter().filter(|p| !p.gone));
        let mut machines: Vec<&str> = db.agents.iter().map(|a| &*a.machine).collect();
        machines.sort_by_key(|m| m.to_lowercase());
        w.points(
            db,
            machines.into_iter().map(Machine).collect::<Vec<_>>().iter(),
        );
        w.points(db, db.vault.iter());
        w.spots.sort_by_key(|s| s.kind);

        w.ways(db, db.agents.iter());
        w.ways(db, db.handed.iter());
        w.ways(db, db.inbox.iter().chain(&*db.snoozed));
        let mut keys: BTreeMap<(&str, &str), Vec<&Lease>> = BTreeMap::new();
        for l in db.leases.iter() {
            keys.entry((&l.who, &l.from)).or_default().push(l);
        }
        w.ways(db, keys.into_values().map(Keys).collect::<Vec<_>>().iter());

        let mut quiet = vec![];
        for a in db.agents.iter().filter(|a| known(&a.machine)) {
            let machine = Kind::Machines.of(&a.machine);
            quiet.push((Kind::Agents.of(&a.id), machine.clone()));
            if let Some(p) = db.person(&a.id).and_then(|w| db.person(&w.boss)) {
                quiet.push((Kind::People.of(&p.id), machine));
            }
        }
        for c in db.vault.iter() {
            let to = Kind::Keys.of(&c.name);
            quiet.extend(c.open_to.iter().map(|p| (Kind::Agents.of(p), to.clone())));
        }
        let mut seen: HashSet<_> = w
            .roads
            .iter()
            .filter_map(|r| Some((r.from.clone(), r.end.spot()?.to_string())))
            .collect();
        let there: HashSet<&str> = w.spots.iter().map(|s| &*s.id).collect();
        quiet.retain(|(a, b)| {
            there.contains(&**a) && there.contains(&**b) && seen.insert((a.clone(), b.clone()))
        });
        w.quiet = quiet;
        w
    }
    fn points<'a, P: Point + 'a>(&mut self, db: &Db, all: impl Iterator<Item = &'a P>) {
        for spot in all.filter_map(|p| p.spot(db)) {
            if self.spots.iter().all(|s| s.id != spot.id) {
                self.spots.push(spot);
            }
        }
    }
    fn ways<'a, W: Way + 'a>(&mut self, db: &Db, all: impl Iterator<Item = &'a W>) {
        for road in all.filter_map(|w| w.road(db)) {
            let there = |id: &str| self.spots.iter().any(|s| s.id == id);
            let ends = road.end.spot().is_none_or(there);
            let twice = self.roads.iter().any(|r| r.id == road.id);
            if !twice && there(&road.from) && ends {
                self.roads.push(road);
            }
        }
    }
    pub fn spot(&self, id: &str) -> Option<&Spot> {
        self.spots.iter().find(|s| s.id == id)
    }
    pub fn road(&self, id: &str) -> Option<&Road> {
        self.roads.iter().find(|r| r.id == id)
    }
    /// How many roads move, and how many wait for you.
    pub fn count(&self) -> (usize, usize) {
        let mine = |r: &&Road| matches!(r.gate, Gate::Ask { mine: true, .. });
        (
            self.roads.iter().filter(|r| !r.waits()).count(),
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
    fn busy(&self, spot: &str) -> bool {
        self.roads.iter().any(|r| r.touches(spot))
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

/// Where the columns stand in a panel of this width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cols {
    /// The left names begin, and their ways begin.
    pub l0: f32,
    pub lp: f32,
    /// The straight part, with the gate in it.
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
    /// Behind a question nothing went yet.
    pub beyond: Option<Path>,
    pub back: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Fibre {
    pub from: String,
    pub to: String,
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
    /// The gate stands from here to here. Not where nothing is on its way or could be.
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
        let folds = [true, false].map(|left| fold(w, left, room, open));
        let count = |n: usize| {
            let kinds = Kind::ALL.into_iter().filter(|k| k.left() == (n == 0));
            kinds.map(|k| lines(w, k, &folds[n]).len()).sum::<usize>()
        };
        let most = count(0).max(count(1)).max(1) as f32;
        let row = ((room / most * 2.0).floor() / 2.0).clamp(LEAST, TALL);
        let mut at: HashMap<String, f32> = HashMap::new();
        let mut group = |left: bool, folds: &HashSet<Kind>| {
            let mut all = vec![];
            for k in Kind::ALL.into_iter().filter(|k| k.left() == left) {
                for what in lines(w, k, folds) {
                    let y = TOP + row * (all.len() as f32 + 0.5);
                    match &what {
                        Row::Spot(id) => {
                            at.insert(id.clone(), y);
                        }
                        // The ways of what is folded end at the line that stands for them.
                        Row::Folded(..) => {
                            let hidden = w.spots.iter().filter(|s| s.kind == k && !w.busy(&s.id));
                            at.extend(hidden.map(|s| (s.id.clone(), y)));
                        }
                        Row::Title(..) => {}
                    }
                    all.push(Line { y, what });
                }
            }
            all
        };
        let lines = [group(true, &folds[0]), group(false, &folds[1])];
        let end = TOP + row * lines[0].len().max(lines[1].len()) as f32;

        let y = |id: &str| at.get(id).copied().unwrap_or(TOP);
        let many = w.spots.len() > 40;
        let mid = |r: &Road| (y(&r.from) + r.end.spot().map_or(y(&r.from), y)) / 2.0;
        let mut roads: Vec<&Road> = w.roads.iter().collect();
        roads.sort_by(|a, b| mid(a).total_cmp(&mid(b)));
        // Points that share a line share their ways too.
        let mut quiet: Vec<(f32, f32, &(String, String))> = vec![];
        for q in &w.quiet {
            let ends = (y(&q.0), y(&q.1));
            if !quiet.iter().any(|o| (o.0, o.1) == ends) {
                quiet.push((ends.0, ends.1, q));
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
        let mut fibre = |q: &(f32, f32, &(String, String)), at_y: &mut f32| {
            let path = Path::from(x.lp, q.0)
                .sway(x.c0, *at_y)
                .line(x.c1, *at_y)
                .sway(x.rp, q.1);
            fibres.push(Fibre {
                from: q.2.0.clone(),
                to: q.2.1.clone(),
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
            Row::Folded(k, _) => Some((l.y, folded(*k))),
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
/// What the line with the quiet points of one kind is called.
pub fn folded(k: Kind) -> String {
    format!("folded:{}", k.name())
}
/// The lines of one kind, its title first. A kind without anything has none.
fn lines(w: &World, kind: Kind, folds: &HashSet<Kind>) -> Vec<Row> {
    let all: Vec<&Spot> = w.spots.iter().filter(|s| s.kind == kind).collect();
    if all.is_empty() {
        return vec![];
    }
    let (shown, hidden): (Vec<&Spot>, Vec<&Spot>) = all
        .iter()
        .partition(|s| !folds.contains(&kind) || w.busy(&s.id));
    let mut lines = vec![Row::Title(kind, all.len())];
    lines.extend(shown.into_iter().map(|s| Row::Spot(s.id.clone())));
    if !hidden.is_empty() {
        lines.push(Row::Folded(kind, hidden.len()));
    }
    lines
}
/// Folds the kind with the most quiet points first, until the rest fits. What moves never folds.
fn fold(w: &World, left: bool, room: f32, open: bool) -> HashSet<Kind> {
    let mut folds = HashSet::new();
    if open {
        return folds;
    }
    let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|k| k.left() == left).collect();
    let quiet = |k: Kind| {
        let all = w.spots.iter().filter(|s| s.kind == k && !w.busy(&s.id));
        all.count()
    };
    while kinds
        .iter()
        .map(|k| lines(w, *k, &folds).len())
        .sum::<usize>() as f32
        * LEAST
        > room
    {
        let next = kinds
            .iter()
            .filter(|k| !folds.contains(*k) && quiet(**k) > 1)
            .max_by_key(|k| quiet(**k));
        let Some(next) = next else { break };
        folds.insert(*next);
    }
    folds
}
fn lane(r: &Road, x: &Cols, at: f32, y: &impl Fn(&str) -> f32) -> Lane {
    let from = [x.lp, y(&r.from)];
    let start = Path::from(from[0], from[1]).sway(x.c0, at);
    let (path, beyond, to, back) = match &r.end {
        // It turns at the gate and lies under itself.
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
                (start.line(x.gate, at), Some(rest), Some(to), true)
            } else {
                (turn(start.line(x.gate - 5.0, at), at), None, Some(to), true)
            }
        }
        End::To(id) => {
            let to = [x.rp, y(id)];
            if r.waits() {
                let rest = Path::from(x.gate + 12.0, at).line(x.c1, at);
                let rest = rest.sway(to[0], to[1]);
                (start.line(x.gate, at), Some(rest), Some(to), false)
            } else {
                let path = start.line(x.c1, at).sway(to[0], to[1]);
                (path, None, Some(to), false)
            }
        }
        End::Gate => (start.line(x.gate, at), None, None, false),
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
