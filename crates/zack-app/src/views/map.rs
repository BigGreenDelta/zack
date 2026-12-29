//! The map: who goes where right now. Quiet roads are thin and grey, what is on its way has the colour
//! of its project. It is the one page where these colours draw lines, see DESIGN_SYSTEM §2.
use super::Room;
use super::widgets::*;
use crate::icons;
use crate::map::{self, End, Gate, LEGEND, Lane, NARROW, Plan, Road, Row, Spot, World, age};
use crate::model::*;
use crate::state::map::{MapAct, Runs};
use crate::state::{AccessTab, Act, AgentTab, Screen, State, left};
use crate::theme::Tokens;
use crate::views::motion;
use chrono::TimeDelta;
use rune::{Color, Cx, El, LineCap, Shape, StrokeStyle, col, el, row};
use std::collections::HashSet;
use std::f32::consts::TAU;
use zack_i18n::{lower, t, tn, worded};

/// The header of the page above, and the table head.
const HEADER: f32 = 44.0;
const HEAD: f32 = 34.0;
/// The strip with the legend.
const FOOT: f32 = 34.0;
/// How much is left of what somebody does not point at.
const DIM: f32 = 0.28;
/// So many names stand in one sentence. The rest is a number.
const NAMES: usize = 12;

/// What the header says about all of it. The question that waits for you is a button.
pub fn tools(s: &State, room: Room) -> Vec<El> {
    let (t, w) = (&s.t, s.world());
    if deserted(s, &w) {
        return vec![];
    }
    let (moving, mine) = w.count();
    let mut line = row().items_center();
    if room.list() >= NARROW {
        let words = format!(
            "{} · {}",
            tn!("map.points", w.spots.len()),
            t!("map.moving", moving = moving)
        );
        line = line.child(txt(words, num(META), t.ink3));
    }
    if let Some(id) = w.first_ask() {
        let words = tn!("map.waiting_for_you", mine);
        if room.list() >= NARROW {
            line = line.child(txt(" · ", META, t.ink3));
        }
        let act = Act::Map(MapAct::Decide(id.into()));
        line = line.child(focusable(
            row()
                .key("map-waiting")
                .radius(4.0)
                .hover_fill(t.hover)
                .child(txt(words.clone(), num(META), t.needs.ink))
                .role("button")
                .label(words)
                .on_press(on(act))
                .focusable(true)
                .press_on_return(),
            t,
        ));
    }
    vec![line]
}

pub fn view(s: &State, cx: &mut Cx<State>, room: Room) -> El {
    let size = [room.list(), room.height - HEADER];
    s.map.size.set(size);
    s.map.still.set(cx.is_reduced_motion());
    let world = s.world();
    if deserted(s, &world) {
        return nobody(&s.t);
    }
    let map = if size[0] < NARROW {
        list(s, &world)
    } else {
        let draw = Draw {
            s,
            t: &s.t,
            near: near(s.lit(), &world),
            world: &world,
            plan: &s.map_plan(),
            still: cx.is_reduced_motion(),
        };
        draw.all(size)
    };
    let gaps = [
        (
            s.vault_unavailable,
            "map-keys-unavailable",
            t!("map.keys_unavailable"),
        ),
        (s.access_old, "map-access-old", super::access::old(s)),
    ];
    let missing = gaps.into_iter().filter(|gap| gap.0).map(|(_, key, words)| {
        row()
            .key(key)
            .min_h(FOOT)
            .px(16.0)
            .items_center()
            .child(para(words, META, s.t.needs.ink))
    });
    col().grow(1.0).min_h(0.0).child(map).children(missing)
}
/// Nobody works here yet, and nothing waits for anybody.
fn deserted(s: &State, w: &World) -> bool {
    let known = !s.access_old && !s.vault_unavailable;
    known && s.db.agents.is_empty() && w.roads.is_empty() && s.things().is_empty()
}

/// One sentence, and the one press that changes it.
fn nobody(t: &Tokens) -> El {
    let press = |s: &mut State, tx: &mut rune::Tx| {
        on(Act::Go(Screen::Agents))(s, tx);
        on(Act::AgentTab(AgentTab::Agents))(s, tx);
        on(Act::CopyPrompt)(s, tx);
    };
    let button = button_press(
        t,
        Kind::Primary,
        Some(&icons::PLUG),
        t!("agents.connect_an_agent"),
        "",
        press,
    );
    empty(
        t,
        t!("map.nobody"),
        t!("map.nobody_about"),
        Some(button.key("map-connect")),
    )
}

/// Everything that belongs to what is lit. `None` while nothing is.
fn near(lit: Option<&str>, w: &World) -> Option<HashSet<String>> {
    let lit = lit?;
    let mut near = HashSet::from([lit.to_string()]);
    for r in &w.roads {
        let mut ends = std::iter::once(&*r.from).chain(r.places());
        if r.id == lit || ends.any(|e| e == lit) {
            near.insert(r.id.clone());
            near.insert(r.from.clone());
            near.extend(r.places().map(String::from));
        }
    }
    near.extend(w.beside(lit).map(|p| p.id.clone()));
    Some(near)
}
/// Who has a line to this point, quiet or not.
fn connected(w: &World, spot: &str) -> Option<String> {
    let all: Vec<&str> = w.beside(spot).map(|p| &*p.name).collect();
    let first = all.iter().take(NAMES).copied().collect::<Vec<_>>();
    let first = first.join(", ");
    match all.len() {
        0 => None,
        n if n > NAMES => Some(t!("map.connected_more", names = first, more = n - NAMES)),
        _ => Some(t!("map.connected", names = first)),
    }
}

/// What stands at the end of a way's words, and whether somebody has to act on it.
fn meta(s: &State, r: &Road) -> (String, bool) {
    if let Some(at) = r.silent {
        let seen = age(s.db.now(), at);
        return (t!("sync.no_sign_for", seen = worded(&seen)), false);
    }
    match (&r.gate, &r.end) {
        (Gate::Ask { who, .. }, _) if who.is_empty() => {
            (t!("map.waits_for_an_answer").into(), true)
        }
        (Gate::Ask { who, .. }, _) => (t!("map.decides", who = who), true),
        (_, End::Back(_)) => (t!("map.to", who = end_name(s, r)), false),
        _ => (
            r.last
                .map(|at| worded(&age(s.db.now(), at)).into_owned())
                .unwrap_or_default(),
            false,
        ),
    }
}
/// Everything it leads to, by name.
fn end_name(s: &State, r: &Road) -> String {
    let world = s.world();
    let names = r.places().filter_map(|id| world.spot(id));
    names.map(|p| &*p.name).collect::<Vec<_>>().join(", ")
}
fn from_name(s: &State, r: &Road) -> String {
    let name = r.from.split_once(':').map_or(&*r.from, |x| x.1);
    s.db.name(name).into()
}
/// The whole way in words, for whoever does not see the line.
fn said(s: &State, r: &Road) -> String {
    let mut said = format!("{} {}", r.issue, r.title).trim().to_string();
    let who = from_name(s, r);
    said += ". ";
    said += &match r.end.spot() {
        Some(_) => t!("map.said_from_to", who = who, where = end_name(s, r)),
        None => t!("map.said_from", who = who),
    };
    match &r.gate {
        Gate::Open { left: min, .. } => {
            said += ". ";
            said += &t!("map.said_open", time = left(*min));
        }
        Gate::Ask { .. } => said += &format!(". {}", meta(s, r).0),
        Gate::Free => {}
    }
    let now = s.db.now();
    said += &match (r.silent, r.last) {
        (Some(at), _) => {
            let seen = age(now, at);
            format!(". {}", t!("sync.no_sign_for", seen = worded(&seen)))
        }
        (_, Some(at)) if young(now - at) => format!(". {}", t!("map.said_moved_now")),
        (_, Some(at)) => format!(". {}", t!("map.said_moved", at = worded(&age(now, at)))),
        _ => String::new(),
    };
    said + "."
}
/// Whether something moved in this minute.
fn young(ago: TimeDelta) -> bool {
    ago < TimeDelta::minutes(1)
}
/// Where a press on a way leads: its question, its issue, or the key.
fn leads(r: &Road) -> Act {
    match &r.gate {
        Gate::Ask { id, mine: true, .. } => Act::Map(MapAct::Decide(id.clone())),
        _ if !r.issue.is_empty() => Act::Peek(r.issue.clone()),
        _ => Act::AccessTab(AccessTab::List),
    }
}
/// Number, title and what is to say about it.
fn words(s: &State, r: &Road) -> El {
    let t = &s.t;
    let (meta, needs) = meta(s, r);
    row()
        .items_center()
        .gap(6.0)
        .children((!r.issue.is_empty()).then(|| {
            let i = s.db.issue(&r.issue);
            let draft = i.is_some_and(|i| i.draft);
            let number = i.map_or(&*r.issue, |i| i.number());
            txt(
                if draft { t!("model.draft") } else { number },
                num(META),
                t.ink3,
            )
        }))
        .child(
            cut(&r.title, META_M, t.ink)
                .grow(1.0)
                .w(0.0)
                .help_when_truncated(&*r.title),
        )
        .children((!meta.is_empty()).then(|| {
            let ink = if needs { t.needs.ink } else { t.ink3 };
            cut(meta, num(META), ink).ml(6.0).max_w_frac(0.5)
        }))
}

/// In a narrow window the ways are a list, and nothing is drawn.
fn list(s: &State, w: &World) -> El {
    let t = &s.t;
    if w.roads.is_empty() {
        return empty(t, t!("map.nothing"), t!("map.nothing_about"), None);
    }
    let rows = w.roads.iter().map(|r| {
        let mut under = from_name(s, r);
        if r.end.spot().is_some() {
            under += &format!(" → {}", end_name(s, r));
        }
        if let Gate::Open { left: min, .. } = r.gate {
            under += &format!(" · {}", t!("map.open_for", time = left(min)));
        }
        let colour = ink(t, r);
        focusable(
            row()
                .key(r.id.clone())
                .px(8.0)
                .py(7.0)
                .gap(10.0)
                .items_center()
                .radius(6.0)
                .hover_fill(t.hover)
                .child(el().size(3.0, 28.0).radius(1.5).fill(colour))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(words(s, r))
                        .child(cut(under, META, t.ink3)),
                )
                .role("button")
                .label(said(s, r))
                .on_press(on(leads(r)))
                .focusable(true)
                .press_on_return(),
            t,
        )
    });
    scroll("map-list").px(8.0).py(8.0).gap(1.0).children(rows)
}

struct Draw<'a> {
    s: &'a State,
    t: &'a Tokens,
    world: &'a World,
    plan: &'a Plan,
    near: Option<HashSet<String>>,
    /// The system asks for less motion.
    still: bool,
}
impl Draw<'_> {
    fn all(&self, size: [f32; 2]) -> El {
        let (t, x) = (self.t, self.plan.x);
        let title = |left: f32, words: &str| txt(words, META, t.ink3).absolute(left, 8.0).inert();
        let half = rune::text::measure(t!("map.decision"), &[], META, None).0 / 2.0;
        let head = el()
            .h(HEAD)
            .w_full()
            .child(
                el().pin(Some(8.0), None, Some(8.0), Some(0.0))
                    .h(1.0)
                    .fill(t.line),
            )
            .child(title(x.l0, t!("map.who")))
            .child(title(x.c0 + 2.0, t!("map.what")))
            .child(title(x.gate - half, t!("map.decision")))
            .child(title(x.r0, t!("map.where")));
        let height = self.plan.height - HEAD;
        let page = el()
            .size(size[0], height)
            .child(self.roads(size[0]))
            .children(self.moving(size[0]))
            .children(self.rows())
            .children(self.lanes());
        let body = scroll("map").child(page);
        let mut all = col().grow(1.0).min_h(0.0).child(head).child(body);
        if let Some(foot) = self.details().or_else(|| self.legend(size[0])) {
            all = all.child(foot);
        }
        all
    }
    fn dims(&self, id: &str) -> bool {
        self.near.as_ref().is_some_and(|near| !near.contains(id))
    }
    fn colour(&self, r: &Road) -> Color {
        self.shade(ink(self.t, r), &r.id)
    }
    fn shade(&self, c: Color, id: &str) -> Color {
        if self.dims(id) { c.alpha(c.a * DIM) } else { c }
    }
    /// A picture in the coordinates of the plan, which begins above the table head.
    fn canvas(&self, shape: Shape, width: f32) -> El {
        rune::canvas(shape)
            .size(width, self.plan.height)
            .absolute(0.0, -HEAD)
            .inert()
    }
    fn light(&self, road: &str) -> Option<&Runs> {
        let mut all = self.s.map.lights.iter().filter(|_| !self.still);
        all.find(|l| l.road == road).map(|l| &l.runs)
    }

    /// Every line that lies still, in one picture.
    fn roads(&self, width: f32) -> El {
        let (t, x) = (self.t, self.plan.x);
        let mut shape = Shape::new();
        let lit = self.s.lit();
        // The lit ones go last, or the others would cut through them.
        let (over, under): (Vec<_>, Vec<_>) = self.plan.fibres.iter().partition(|f| {
            lit.is_some_and(|l| f.ends.iter().any(|n| self.world.spots[*n].id == l))
        });
        let all = under.iter().map(|f| (f, false));
        for (f, mine) in all.chain(over.iter().map(|f| (f, true))) {
            let ink = match (&self.near, mine) {
                (_, true) => t.ink2,
                (None, _) => faint(t, 0.13),
                (Some(_), _) => faint(t, 0.13 * 0.55),
            };
            shape = shape.stroke_svg(&f.d, 1.0, LineCap::Butt, ink);
        }
        if let Some([from, to]) = self.plan.gate {
            shape = shape.line([x.gate, from], [x.gate, to], 1.0, LineCap::Butt, t.line2);
        }
        for (lane, r) in self.pairs() {
            let c = self.colour(r);
            for (d, _) in &lane.beyond {
                let dash = StrokeStyle::new()
                    .with_cap(LineCap::Round)
                    .with_dash_array([2.0, 5.0]);
                shape = shape.stroke_svg_styled(&d.d, 1.5, &dash, self.shade(t.idle, &r.id));
            }
            if !matches!(self.light(&r.id), Some(Runs::Opens)) {
                shape = shape.stroke_svg(&lane.path.d, self.width(r), LineCap::Round, c);
            }
            shape = self.ends(shape, lane, r, c);
        }
        self.canvas(shape, width)
    }
    /// A road that was quiet for a minute is thinner.
    fn width(&self, r: &Road) -> f32 {
        let now = self.s.db.now();
        match r.last {
            _ if r.silent.is_some() => 1.0,
            Some(at) if !young(now - at) => 1.5,
            _ => 2.0,
        }
    }
    fn ends(&self, shape: Shape, lane: &Lane, r: &Road, c: Color) -> Shape {
        let [x, y] = lane.from;
        let mut shape = disc(shape, [x, y], 3.0, c);
        // Nothing arrived there yet.
        for (_, [x, y]) in &lane.beyond {
            let ring = circle([*x, *y], 2.5, 1.0);
            shape = disc(shape, [*x, *y], 3.25, self.t.panel_solid);
            shape = shape.stroke(ring, 1.25, self.shade(self.t.idle, &r.id));
        }
        let Some([x, y]) = lane.to.filter(|_| !r.waits()) else {
            return shape;
        };
        if lane.back {
            let head = [[x + 6.0, y - 4.0], [x, y], [x + 6.0, y + 4.0]];
            shape.stroke(head, 1.75, c)
        } else {
            disc(shape, [x, y], 3.0, c)
        }
    }
    fn pairs(&self) -> impl Iterator<Item = (&Lane, &Road)> {
        let all = self.plan.lanes.iter();
        all.filter_map(|l| Some((l, self.world.road(&l.road)?)))
    }

    /// What is on its way in this moment. Each light is one thing that happened.
    fn moving(&self, width: f32) -> Vec<El> {
        let t = self.t;
        let mut all = vec![];
        for (lane, r) in self.pairs() {
            let c = self.colour(r);
            match self.light(&r.id) {
                Some(Runs::Along(tail)) => {
                    // Solid pieces, one over the other, each one closer to the head and brighter.
                    for (n, piece) in tail.iter().enumerate() {
                        let last = tail.len() - 1;
                        let c = c.mix(t.ink, (n + 1) as f32 / (last + 1) as f32);
                        let w = if n + 2 > last { 2.75 } else { 2.5 };
                        let line = Shape::new().stroke_svg(&lane.path.d, w, LineCap::Round, c);
                        let e = self.canvas(line, width).live_trim(piece);
                        all.push(e.key(format!("light-{n}-{}", r.id)));
                    }
                }
                Some(Runs::Opens) => {
                    let d = &lane.path.d;
                    let line = Shape::new().stroke_svg(d, self.width(r), LineCap::Round, c);
                    let e = self.canvas(line, width).key(format!("opens-{}", r.id));
                    all.push(motion::grow(e));
                }
                None => {}
            }
        }
        all
    }

    /// Both columns with names.
    fn rows(&self) -> Vec<El> {
        let (t, x) = (self.t, self.plan.x);
        let mut all = vec![];
        for (left, lines) in [true, false].into_iter().zip(&self.plan.lines) {
            // The padding of a row hangs over, so its picture stands on the column's edge.
            let (from, to) = if left {
                (x.l0 - 8.0, x.lp - 6.0)
            } else {
                (x.r0 - 8.0, x.r1 + 8.0)
            };
            let high = self.plan.row.min(28.0);
            for line in lines {
                let place = |e: El| {
                    e.absolute(from, line.y - high / 2.0 - HEAD)
                        .size(to - from, high)
                        .px(8.0)
                        .gap(8.0)
                        .items_center()
                };
                all.push(match &line.what {
                    Row::Title(kind, n) => place(row())
                        .gap(6.0)
                        .child(txt(kind.name(), META, t.ink3))
                        .child(txt(n.to_string(), num(META), t.ink3)),
                    Row::Folded(kind, n) | Row::Unfolded(kind, n) => {
                        let many = lower(kind.name());
                        let (words, icon, said) = match line.what {
                            Row::Folded(..) => (
                                row().child(txt(t!("map.quiet", count = n), num(META), t.ink3)),
                                &icons::CHEV,
                                t!("map.show_quiet", count = n, kind = many),
                            ),
                            _ => (
                                row()
                                    .gap(6.0)
                                    .child(txt(kind.name(), META, t.ink3))
                                    .child(txt(n.to_string(), num(META), t.ink3)),
                                &icons::DOWN,
                                t!("map.fold_quiet", kind = many),
                            ),
                        };
                        focusable(
                            place(row())
                                .key(map::folded(*kind))
                                .radius(6.0)
                                .hover_fill(t.hover)
                                .child(words)
                                .child(ic(icon, 12.0, t.ink3))
                                .role("button")
                                .label(said)
                                .on_press(on(Act::Map(MapAct::Unfold)))
                                .focusable(true)
                                .press_on_return(),
                            t,
                        )
                    }
                    Row::Spot(id) => match self.world.spot(id) {
                        Some(spot) => self.spot(spot, place(row())),
                        None => continue,
                    },
                });
            }
        }
        all
    }
    fn spot(&self, p: &Spot, e: El) -> El {
        let t = self.t;
        let dense = self.plan.dense();
        let busy = self.world.busy(&p.id);
        let style = match (dense, busy) {
            (true, true) => META_M,
            (true, false) => META,
            (false, true) => MEDIUM,
            (false, false) => BODY,
        };
        let ink = if busy { t.ink } else { t.ink3 };
        let (aside, room) = match p.kind {
            map::Kind::Machines if p.agents == 0 => (String::new(), 0.0),
            map::Kind::Machines => (tn!("map.agents", p.agents), self.plan.x.r1 - self.plan.x.r0),
            _ if dense => (String::new(), 0.0),
            // Its road leads to the machine too.
            _ => (p.at.clone(), self.plan.x.lp - self.plan.x.l0 - 16.0),
        };
        // The name goes first.
        let wide = |l: &str, style| rune::text::measure(l, &[], style, None).0;
        let words = wide(&p.name, style) + wide(&aside, META) + size_of_face(dense) + 16.0;
        let aside = if words <= room {
            aside
        } else {
            Default::default()
        };
        let mut e = e
            .key(p.id.clone())
            .radius(6.0)
            .child(self.face(p, busy))
            .child(
                cut(&p.name, style, ink)
                    .grow(1.0)
                    .w(0.0)
                    .help_when_truncated(&*p.name),
            );
        if !aside.is_empty() {
            e = e.child(
                cut(&*aside, num(META), t.ink3)
                    .max_w_frac(0.5)
                    .help_when_truncated(&*aside),
            );
        }
        if self.s.map.pin.as_ref() == Some(&p.id) {
            e = e.fill(t.selected);
        }
        if self.dims(&p.id) {
            e = e.opacity(DIM);
        }
        let act = Act::Map(MapAct::Pin(Some(p.id.clone())));
        let e = e
            .role("button")
            .label(self.said(p))
            .checked(self.s.map.pin.as_ref() == Some(&p.id))
            .on_press(on(act));
        focusable(over(e, &p.id), t)
    }
    fn said(&self, p: &Spot) -> String {
        let mut said = p.name.clone();
        let kind = match p.kind {
            map::Kind::People => t!("map.person"),
            map::Kind::Agents => t!("map.agent"),
            map::Kind::Machines => t!("map.computer"),
            map::Kind::Services => t!("map.service"),
            map::Kind::Folders => t!("map.folder"),
            map::Kind::Visitors => t!("map.visitor"),
            map::Kind::Keys => t!("map.a_collection"),
        };
        said += ", ";
        said += &match &*p.at {
            "" => kind.to_string(),
            place => t!("map.is_at", what = kind, place = place),
        };
        let silent = |r: &Road| r.silent.is_some() && r.from == p.id;
        if p.kind == map::Kind::Agents {
            said += &match self.world.roads.iter().any(silent) {
                true if p.state == AgentState::Idle => format!(", {}", t!("map.no_sign")),
                _ => format!(", {}", lower(p.state.name())),
            };
        }
        let touch = |r: &&Road| r.from == p.id || r.places().any(|x| x == p.id);
        said += &match self.world.roads.iter().filter(touch).count() {
            0 => format!(", {}", t!("map.is_quiet")),
            n => format!(", {}", tn!("map.ways", n)),
        };
        match connected(self.world, &p.id) {
            Some(names) => format!("{said}. {names}."),
            None => said,
        }
    }
    /// The whole name of the point somebody pressed, and where its lines lead. It stands where the
    /// legend was.
    fn details(&self) -> Option<El> {
        let (t, p) = (self.t, self.world.spot(self.s.map.pin.as_ref()?)?);
        let mut name = p.name.clone();
        if !p.at.is_empty() {
            name += &format!(" · {}", p.at);
        }
        let names = connected(self.world, &p.id);
        let names = match (names, &*p.also) {
            (Some(names), "") => names,
            (Some(names), also) => format!("{names}. {}", t!("map.open_to", who = also)),
            (None, "") => t!("map.connected_with_nothing").into(),
            (None, also) => t!("map.open_to", who = also),
        };
        Some(
            col()
                .key("map-details")
                .px(16.0)
                .py(8.0)
                .gap(2.0)
                .child(para(name, META_M, t.ink))
                .child(para(names, META, t.ink3)),
        )
    }
    fn face(&self, p: &Spot, busy: bool) -> El {
        let t = self.t;
        let size = size_of_face(self.plan.dense()) - 2.0;
        let ink = if busy { t.ink2 } else { t.ink3 };
        let icon = |i| ic(i, size, ink);
        let drawn = match p.kind {
            map::Kind::People => return badge_sized(self.s, &p.what, size + 2.0),
            map::Kind::Agents => {
                let client = self.s.db.person(&p.what).map_or("", |w| &w.client);
                crate::marks::one(&[client, &p.name, &p.what], size, ink)
            }
            map::Kind::Machines => icon(&icons::MONITOR),
            map::Kind::Folders => icon(&icons::FOLDER),
            map::Kind::Visitors => icon(&icons::SCREEN),
            map::Kind::Services | map::Kind::Keys => match zack_proto::mark::of(&p.name) {
                Some(_) => crate::marks::one(&[&p.name], size, ink),
                None if p.kind == map::Kind::Keys => icon(&icons::KEY),
                None => icon(&icons::PLUG),
            },
        };
        let mut face = el()
            .size(size + 2.0, size + 2.0)
            .items_center()
            .child(drawn);
        let state = match p.state {
            AgentState::Waiting => Some(t.needs.glyph),
            AgentState::Working | AgentState::HandingOff => Some(t.working.glyph),
            AgentState::Idle | AgentState::Unknown => None,
        };
        if let Some(c) = state.filter(|_| p.kind == map::Kind::Agents) {
            face = face.child(
                el().size(8.0, 8.0)
                    .radius(4.0)
                    .fill(t.panel_solid)
                    .items_center()
                    .justify_center()
                    .pin(None, None, Some(-3.0), Some(-3.0))
                    .child(dot(6.0, c)),
            );
        }
        face
    }

    /// The words on every road, and what stands in the column for decisions.
    fn lanes(&self) -> Vec<El> {
        let (t, x) = (self.t, self.plan.x);
        let mut all = vec![];
        for (lane, r) in self.pairs() {
            let y = lane.y - HEAD;
            let dim = |e: El| if self.dims(&r.id) { e.opacity(DIM) } else { e };
            let words = words(self.s, r)
                .key(r.id.clone())
                .absolute(x.c0, y - 21.0)
                .size(x.gate - 16.0 - x.c0, 20.0)
                .px(2.0)
                .radius(4.0)
                .role("button")
                .label(said(self.s, r))
                .on_press(on(leads(r)));
            all.push(dim(focusable(over(words, &r.id), t)));
            let ring = match &r.gate {
                Gate::Free => continue,
                Gate::Open { left: min, of } => {
                    let ink = if *min < 10 { t.needs.ink } else { t.ink2 };
                    all.push(dim(txt(left(*min), num(META), ink)
                        .absolute(x.gate + 13.0, y - 20.0)
                        .inert()));
                    self.dial(r, *min as f32 / *of as f32)
                }
                Gate::Ask { .. } => {
                    let shape = disc(Shape::new(), [12.0, 12.0], 9.0, t.panel_solid);
                    let shape = shape.stroke(circle([12.0, 12.0], 5.75, 1.0), 1.5, t.needs.glyph);
                    let shape = disc(shape, [12.0, 12.0], 2.75, t.needs.glyph);
                    el().child(rune::canvas(shape).size(24.0, 24.0))
                }
            };
            let (label, act) = match &r.gate {
                Gate::Open { left: min, .. } => (
                    t!("map.open_the_list", title = r.title, time = left(*min)),
                    Act::AccessTab(AccessTab::List),
                ),
                _ => (
                    t!("map.open_the_question", what = meta(self.s, r).0),
                    leads(r),
                ),
            };
            let ring = ring
                .key(format!("gate-{}", r.id))
                .absolute(x.gate - 12.0, y - 12.0)
                .size(24.0, 24.0)
                .radius(12.0)
                .role("button")
                .help(&*label)
                .label(label)
                .on_press(on(act));
            all.push(dim(focusable(over(ring, &r.id), t)));
        }
        all
    }
    /// How much of its time a key has left.
    fn dial(&self, r: &Road, part: f32) -> El {
        let t = self.t;
        let mid = [12.0, 12.0];
        let c = ink(t, r);
        let back = disc(Shape::new(), mid, 9.0, t.panel_solid);
        let back = back.stroke(circle(mid, 6.0, 1.0), 2.0, t.line2);
        let arc = Shape::new().stroke(circle(mid, 6.0, part.clamp(0.02, 1.0)), 2.0, c);
        let arc = rune::canvas(arc).size(24.0, 24.0).absolute(0.0, 0.0);
        let arc = if matches!(self.light(&r.id), Some(Runs::Opens)) {
            motion::ring(arc.key("arc-new"))
        } else {
            arc.key("arc")
        };
        el().child(rune::canvas(back).size(24.0, 24.0)).child(arc)
    }

    fn legend(&self, width: f32) -> Option<El> {
        let t = self.t;
        let picture = |shape: Shape| rune::canvas(shape).size(20.0, 16.0);
        let line = |from: f32, to: f32, w: f32, c: Color| {
            Shape::new().line([from, 8.0], [to, 8.0], w, LineCap::Round, c)
        };
        let c = t.bead(crate::theme::Bead::ALL[0]);
        let mid = [10.0, 8.0];
        let open = Shape::new().stroke(circle(mid, 6.0, 1.0), 2.0, t.line2);
        let asks = Shape::new().stroke(circle(mid, 5.75, 1.0), 1.5, t.needs.glyph);
        let parts = [
            (
                line(1.0, 19.0, 2.0, c).line([10.0, 8.0], [19.0, 8.0], 2.75, LineCap::Round, t.ink),
                t!("map.legend_moves"),
            ),
            (line(1.0, 19.0, 1.0, faint(t, 0.13)), t!("map.legend_quiet")),
            (
                open.stroke(circle(mid, 6.0, 0.7), 2.0, c),
                t!("map.legend_open"),
            ),
            (
                disc(asks, mid, 2.75, t.needs.glyph),
                t!("map.waits_for_an_answer"),
            ),
        ];
        let words = |l: &str| rune::text::measure(l, &[], META, None).0 + 28.0 + 20.0;
        let fits = parts.iter().map(|p| words(p.1)).sum::<f32>() + 32.0 <= width;
        fits.then(|| {
            row()
                .h(FOOT)
                .px(16.0)
                .gap(20.0)
                .items_center()
                .children(parts.into_iter().map(|(shape, l)| {
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(picture(shape))
                        .child(txt(l, META, t.ink3))
                }))
        })
    }
}
/// The colour of its project, while somebody is known to be on it.
fn ink(t: &Tokens, r: &Road) -> Color {
    match r.silent {
        Some(_) => t.idle,
        None => r.bead.map_or(t.ink3, |b| t.bead(b)),
    }
}
fn size_of_face(dense: bool) -> f32 {
    if dense { 16.0 } else { 18.0 }
}
/// Lights the ways of this while the pointer is on it. The arrow keys reach it on every system, and
/// Enter presses it.
fn over(e: El, id: &str) -> El {
    let id = id.to_string();
    let e = e.focusable(true).press_on_return();
    e.on_hover_change(move |s: &mut State, over, tx| {
        tx.instant();
        if over {
            s.map.over = Some(id.clone());
        } else {
            s.map.over.take_if(|o| *o == id);
        }
    })
}
/// A quiet road: so much ink on the panel, as the eye counts it. It is solid, or many roads that begin
/// at one point would add up to a bright one there.
fn faint(t: &Tokens, part: f32) -> Color {
    let (a, b) = (t.panel_solid.to_oklab(), t.ink.to_oklab());
    Color::from_oklab(std::array::from_fn(|n| a[n] + (b[n] - a[n]) * part))
}
/// `part` of a circle, from the top.
fn circle([x, y]: [f32; 2], r: f32, part: f32) -> Vec<[f32; 2]> {
    let n = (48.0 * part).ceil().max(2.0);
    (0..=n as usize)
        .map(|k| {
            let a = part * k as f32 / n * TAU - TAU / 4.0;
            [x + r * a.cos(), y + r * a.sin()]
        })
        .collect()
}
fn disc(shape: Shape, [x, y]: [f32; 2], r: f32, c: Color) -> Shape {
    shape.rounded_rect([x - r, y - r, 2.0 * r, 2.0 * r], r, c)
}
const _: () = assert!(LEGEND >= FOOT);
