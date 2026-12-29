//! The map: who goes where right now. Quiet roads are thin and grey, what is on its way has the colour
//! of its project. It is the one page where these colours draw lines, see DESIGN_SYSTEM §2.
use super::Room;
use super::widgets::*;
use crate::icons;
use crate::map::{self, End, Gate, LEGEND, Lane, NARROW, Plan, Road, Row, Spot, World, age};
use crate::model::*;
use crate::state::map::{MapAct, Runs};
use crate::state::{Act, AgentTab, State, left};
use crate::theme::Tokens;
use crate::views::motion;
use rune::{Color, Cx, El, LineCap, Shape, StrokeStyle, col, el, row};
use std::collections::HashSet;
use std::f32::consts::TAU;

/// The header of the page above, and the table head.
const HEADER: f32 = 44.0;
const HEAD: f32 = 34.0;
/// The strip with the legend.
const FOOT: f32 = 34.0;
/// How much is left of what somebody does not point at.
const DIM: f32 = 0.28;

/// What the header says about all of it. The question that waits for you is a button.
pub fn tools(s: &State, room: Room) -> Vec<El> {
    let t = &s.t;
    let w = World::of(&s.db);
    let (moving, mine) = w.count();
    let mut line = row().items_center();
    if room.list() >= NARROW {
        let words = format!("{} · {moving} moving", points(w.spots.len()));
        line = line.child(txt(words, num(META), t.ink3));
    }
    if let Some(id) = w.first_ask() {
        let words = format!("{mine} waiting for you");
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
fn points(n: usize) -> String {
    match n {
        1 => "1 point".into(),
        n => format!("{n} points"),
    }
}

pub fn view(s: &State, cx: &mut Cx<State>, room: Room) -> El {
    let size = [room.list(), room.height - HEADER];
    s.map.size.set(size);
    if s.db.agents.is_empty() {
        return nobody(&s.t);
    }
    let world = World::of(&s.db);
    let plan = Plan::new(&world, size, s.map.open);
    if size[0] < NARROW {
        return list(s, &world, &plan);
    }
    let draw = Draw {
        s,
        t: &s.t,
        near: near(s.lit(), &world),
        world: &world,
        plan: &plan,
        still: cx.is_reduced_motion(),
    };
    draw.all(size)
}

/// One sentence, and the one press that changes it.
fn nobody(t: &Tokens) -> El {
    let press = |s: &mut State, tx: &mut rune::Tx| {
        on(Act::AgentTab(AgentTab::Agents))(s, tx);
        on(Act::CopyPrompt)(s, tx);
    };
    let button = button_press(
        t,
        Kind::Primary,
        Some(&icons::PLUG),
        "Connect an agent",
        "",
        press,
    );
    empty(
        t,
        "Nobody is on the map yet",
        "Connect an agent, and you see here who works where and which keys are open.",
        Some(button.key("map-connect")),
    )
}

/// Everything that belongs to what is lit. `None` while nothing is.
fn near(lit: Option<&str>, w: &World) -> Option<HashSet<String>> {
    let lit = lit?;
    let mut near = HashSet::from([lit.to_string()]);
    for r in &w.roads {
        let ends = [Some(&*r.from), r.end.spot()];
        if r.id == lit || ends.contains(&Some(lit)) {
            near.insert(r.id.clone());
            near.extend(ends.into_iter().flatten().map(String::from));
        }
    }
    for (a, b) in &w.quiet {
        if a == lit || b == lit {
            near.extend([a.clone(), b.clone()]);
        }
    }
    Some(near)
}

/// What stands at the end of a way's words, and whether somebody has to act on it.
fn meta(s: &State, r: &Road) -> (String, bool) {
    match (&r.gate, &r.end) {
        (Gate::Ask { who, .. }, _) if who.is_empty() => ("Waits for an answer".into(), true),
        (Gate::Ask { who, .. }, _) => (format!("{who} decides"), true),
        (_, End::Back(_)) => (format!("to {}", end_name(s, r)), false),
        _ => (
            r.last.map(|at| age(s.db.now(), at)).unwrap_or_default(),
            false,
        ),
    }
}
fn end_name(s: &State, r: &Road) -> String {
    let id = r.end.spot().unwrap_or_default();
    let name = id.split_once(':').map_or(id, |x| x.1);
    match &r.end {
        End::Back(_) => s.db.name(name).into(),
        _ => name.into(),
    }
}
fn from_name(s: &State, r: &Road) -> String {
    let name = r.from.split_once(':').map_or(&*r.from, |x| x.1);
    s.db.name(name).into()
}
/// The whole way in words, for whoever does not see the line.
fn said(s: &State, r: &Road) -> String {
    let mut said = format!("{} {}", r.issue, r.title).trim().to_string();
    said += &format!(". From {}", from_name(s, r));
    if r.end.spot().is_some() {
        said += &format!(" to {}", end_name(s, r));
    }
    match &r.gate {
        Gate::Open { left: min, .. } => said += &format!(". Open for {}", left(*min)),
        Gate::Ask { .. } => said += &format!(". {}", meta(s, r).0),
        Gate::Free => {}
    }
    if let Some(at) = r.last {
        said += &match age(s.db.now(), at).as_str() {
            "now" => ". Moved just now".into(),
            age => format!(". Moved {age} ago"),
        };
    }
    said + "."
}
/// Where a press on a way leads: its question, its issue, or the key.
fn leads(r: &Road) -> Act {
    match &r.gate {
        Gate::Ask { id, .. } => Act::Map(MapAct::Decide(id.clone())),
        _ if !r.issue.is_empty() => Act::Peek(r.issue.clone()),
        _ => Act::AgentTab(AgentTab::Vault),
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
            txt(if draft { "Draft" } else { number }, num(META), t.ink3)
        }))
        .child(cut(&r.title, META_M, t.ink).grow(1.0).w(0.0))
        .children((!meta.is_empty()).then(|| {
            let ink = if needs { t.needs.ink } else { t.ink3 };
            cut(meta, num(META), ink).ml(6.0).max_w_frac(0.5)
        }))
}

/// In a narrow window the ways are a list, and nothing is drawn.
fn list(s: &State, w: &World, plan: &Plan) -> El {
    let t = &s.t;
    if w.roads.is_empty() {
        return empty(
            t,
            "Nothing is on its way",
            "Work, handovers and open keys show up here as soon as they move.",
            None,
        );
    }
    let roads = plan.lanes.iter().filter_map(|l| w.road(&l.road));
    let rows = roads.map(|r| {
        let mut under = from_name(s, r);
        if r.end.spot().is_some() {
            under += &format!(" → {}", end_name(s, r));
        }
        if let Gate::Open { left: min, .. } = r.gate {
            under += &format!(" · open for {}", left(min));
        }
        let colour = r.bead.map_or(t.ink3, |b| t.bead(b));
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
        let gate = rune::text::measure("Gate", &[], META, None).0;
        let head = el()
            .h(HEAD)
            .w_full()
            .child(
                el().pin(Some(8.0), None, Some(8.0), Some(0.0))
                    .h(1.0)
                    .fill(t.line),
            )
            .child(title(x.l0, "Who"))
            .child(title(x.c0 + 2.0, "On the road"))
            .child(title(x.gate - gate / 2.0, "Gate"))
            .child(title(x.r0, "Where"));
        let height = self.plan.height.max(self.next_end()) - HEAD;
        let page = el()
            .size(size[0], height)
            .child(self.roads(size[0]))
            .children(self.moving(size[0]))
            .children(self.rows())
            .children(self.lanes())
            .children(self.next());
        let body = scroll("map").child(page);
        let mut all = col().grow(1.0).min_h(0.0).child(head).child(body);
        if let Some(legend) = self.legend(size[0]) {
            all = all.child(legend);
        }
        all
    }
    fn dims(&self, id: &str) -> bool {
        self.near.as_ref().is_some_and(|near| !near.contains(id))
    }
    fn colour(&self, r: &Road) -> Color {
        let c = r.bead.map_or(self.t.ink3, |b| self.t.bead(b));
        self.shade(c, &r.id)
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
        let (over, under): (Vec<_>, Vec<_>) = self
            .plan
            .fibres
            .iter()
            .partition(|f| lit.is_some_and(|l| f.from == l || f.to == l));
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
            if let Some(d) = &lane.beyond {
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
        let old = |at| age(now, at) != "now";
        if r.last.is_some_and(old) { 1.5 } else { 2.0 }
    }
    fn ends(&self, shape: Shape, lane: &Lane, r: &Road, c: Color) -> Shape {
        let [x, y] = lane.from;
        let mut shape = disc(shape, [x, y], 3.0, c);
        let Some([x, y]) = lane.to else {
            return shape;
        };
        if r.waits() {
            // Nothing arrived there yet.
            let ring = circle([x, y], 2.5, 1.0);
            shape = disc(shape, [x, y], 3.25, self.t.panel_solid);
            shape.stroke(ring, 1.25, self.shade(self.t.idle, &r.id))
        } else if lane.back {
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
                    Row::Folded(kind, n) => {
                        let label = format!("{n} quiet");
                        focusable(
                            place(row())
                                .key(map::folded(*kind))
                                .radius(6.0)
                                .hover_fill(t.hover)
                                .child(txt(label, num(META), t.ink3))
                                .child(ic(&icons::CHEV, 12.0, t.ink3))
                                .role("button")
                                .label(format!("Show {n} quiet {}", kind.name().to_lowercase()))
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
        let mut roads = self.world.roads.iter();
        let busy = roads.any(|r| r.from == p.id || r.end.spot() == Some(&p.id));
        let style = match (dense, busy) {
            (true, true) => META_M,
            (true, false) => META,
            (false, true) => MEDIUM,
            (false, false) => BODY,
        };
        let ink = if busy { t.ink } else { t.ink3 };
        let aside = match p.kind {
            map::Kind::Machines if p.agents == 1 => "1 agent".into(),
            map::Kind::Machines => format!("{} agents", p.agents),
            _ if dense => String::new(),
            // Its road leads to the machine too, so the name goes first.
            _ => {
                let wide = |l: &str, style| rune::text::measure(l, &[], style, None).0;
                let words = wide(&p.name, style) + wide(&p.at, META);
                let room = self.plan.x.lp - self.plan.x.l0 - size_of_face(dense) - 32.0;
                if words <= room {
                    p.at.clone()
                } else {
                    String::new()
                }
            }
        };
        let mut e = e
            .key(p.id.clone())
            .radius(6.0)
            .child(self.face(p, busy))
            .child(cut(&p.name, style, ink).grow(1.0).w(0.0));
        if !aside.is_empty() {
            e = e.child(cut(aside, num(META), t.ink3).max_w_frac(0.5));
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
            map::Kind::People => "person",
            map::Kind::Agents => "agent",
            map::Kind::Machines => "machine",
            map::Kind::Keys => "keys",
        };
        said += &format!(", {kind}");
        if !p.at.is_empty() {
            said += &format!(" on {}", p.at);
        }
        if p.kind == map::Kind::Agents {
            said += &format!(", {}", p.state.name().to_lowercase());
        }
        let touch = |r: &&Road| r.from == p.id || r.end.spot() == Some(&p.id);
        match self.world.roads.iter().filter(touch).count() {
            0 => said + ", quiet",
            1 => said + ", 1 way",
            n => format!("{said}, {n} ways"),
        }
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
            map::Kind::Keys => match zack_proto::mark::of(&p.name) {
                Some(_) => crate::marks::one(&[&p.name], size, ink),
                None => icon(&icons::KEY),
            },
        };
        let mut face = el()
            .size(size + 2.0, size + 2.0)
            .items_center()
            .child(drawn);
        let state = match p.state {
            AgentState::Waiting => Some(t.needs.glyph),
            AgentState::Working | AgentState::HandingOff => Some(t.working.glyph),
            AgentState::Idle => None,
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

    /// The words on every road, and what stands at the gate.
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
                    format!("{}, open for {}. Open the Vault", r.title, left(*min)),
                    Act::AgentTab(AgentTab::Vault),
                ),
                _ => (
                    format!("{}. Open the question", meta(self.s, r).0),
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
        let c = r.bead.map_or(t.ink3, |b| t.bead(b));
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

    /// With this little on the map one sentence says what comes next.
    fn next(&self) -> Option<El> {
        let y = self.next_end();
        (y > 0.0).then(|| {
            let words = if self.s.db.vault.is_empty() {
                "Next: put a key into the Vault. Whoever uses it shows up here."
            } else {
                "Next: connect another agent. It shows up here."
            };
            let x = self.plan.x;
            para(words, META, self.t.ink3)
                .absolute(x.r0, y - 48.0 - HEAD)
                .w(x.r1 - x.r0)
                .inert()
        })
    }
    fn next_end(&self) -> f32 {
        let last = self.plan.lines[1].last().or(self.plan.lines[0].last());
        match last {
            Some(l) if self.world.spots.len() <= 3 => l.y + self.plan.row / 2.0 + 60.0,
            _ => 0.0,
        }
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
                "Something moves, colour of its project",
            ),
            (line(1.0, 19.0, 1.0, faint(t, 0.13)), "May go there, quiet"),
            (
                open.stroke(circle(mid, 6.0, 0.7), 2.0, c),
                "Open until the ring is empty",
            ),
            (
                disc(asks, mid, 2.75, t.needs.glyph),
                "Waits at the gate for an answer",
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
