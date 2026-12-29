//! What the map remembers between two frames: what somebody points at, what it has already shown,
//! and the lights that are on their way.
use super::{AccessTab, Act, Screen, State, Timer};
use crate::map::{Gate, Plan, World};
use chrono::{DateTime, TimeDelta, Utc};
use rune::{Tween, Tx};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// News that comes later than this is history. It sets the time on its road and sends no light.
const NEWS: TimeDelta = TimeDelta::seconds(90);
/// A session whose last sign is this old is asked for, so the answer is there before the sign is too
/// old to go by. Then not again for a while.
const ASK: TimeDelta = TimeDelta::seconds(60);
const AGAIN: TimeDelta = TimeDelta::seconds(45);

#[derive(Default)]
pub struct Map {
    /// What the drawing had to lie in the last time. The keys and the lights go by the same plan.
    pub size: Cell<[f32; 2]>,
    /// The system asks for less motion.
    pub still: Cell<bool>,
    /// What stands on the map, and where. Made once after each change, for all who ask.
    world: RefCell<Option<Rc<World>>>,
    plan: RefCell<Option<(Fit, Rc<Plan>)>>,
    /// The point or road under the pointer, and the one somebody pressed.
    pub over: Option<String>,
    pub pin: Option<String>,
    /// Quiet points stand in lines of their own.
    pub open: bool,
    /// The question that was opened from here. Once it is answered the map comes back.
    pub(super) back: Option<String>,
    /// The roads somebody has seen, and the time each one had. `None` before the first look.
    seen: Option<HashMap<String, Option<DateTime<Utc>>>>,
    /// The keys among them are what the server said, and not what is left from before.
    keys_seen: bool,
    /// The same for the ways of [`State::things`].
    access_seen: bool,
    /// The worker was told that somebody looks at the keys.
    pub(super) keys_told: bool,
    /// When the worker was asked last who still gives signs.
    asked: Option<DateTime<Utc>>,
    pub lights: Vec<Light>,
    count: u64,
}
/// What a plan was made for: the size, and whether quiet points are unfolded.
type Fit = ([f32; 2], bool);
impl Map {
    /// Something changed, so what was made of it is old.
    pub(super) fn forget(&self) {
        self.world.take();
        self.plan.take();
    }
}
/// Something that happened on a road and is shown once.
pub struct Light {
    pub road: String,
    id: u64,
    pub runs: Runs,
}
pub enum Runs {
    /// Something went along. One piece of its tail each.
    Along(Vec<Tween<[f32; 2]>>),
    /// A key was released: its ring closes, then its road grows.
    Opens,
}
#[derive(Clone, Debug, PartialEq)]
pub enum MapAct {
    /// Keeps the ways of a point lit. The same one again lets go.
    Pin(Option<String>),
    /// Shows every quiet point, or folds them again.
    Unfold,
    /// Opens exactly this question.
    Decide(String),
    /// Back from the question to the map.
    Back,
}

impl State {
    pub fn on_map(&self) -> bool {
        self.screen == Screen::Access && self.access_tab == AccessTab::Map
    }
    /// The map is open, and somebody can see it.
    fn sees_map(&self) -> bool {
        self.on_map() && !self.unseen()
    }
    /// What the server says about who may use what.
    pub fn things(&self) -> &[zack_proto::access::Thing] {
        self.allowed.as_ref().map_or(&[], |all| &all.things)
    }
    pub fn world(&self) -> Rc<World> {
        let now = self.db.now();
        let mut kept = self.map.world.borrow_mut();
        if let Some(w) = kept.as_ref().filter(|w| w.until.is_none_or(|t| now < t)) {
            return w.clone();
        }
        self.map.plan.take();
        kept.insert(Rc::new(World::of(&self.db, self.things())))
            .clone()
    }
    pub fn map_plan(&self) -> Rc<Plan> {
        let (world, fit) = (self.world(), (self.map.size.get(), self.map.open));
        let mut kept = self.map.plan.borrow_mut();
        if let Some((_, plan)) = kept.as_ref().filter(|p| p.0 == fit) {
            return plan.clone();
        }
        let plan = Rc::new(Plan::new(&world, fit.0, fit.1));
        kept.insert((fit, plan)).1.clone()
    }
    /// In a narrow window the ways are a list.
    fn narrow(&self) -> bool {
        self.map.size.get()[0] < crate::map::NARROW
    }
    /// What is lit: the thing under the pointer, or else the one that was pressed.
    pub fn lit(&self) -> Option<&str> {
        self.map.over.as_deref().or(self.map.pin.as_deref())
    }
    pub(super) fn map_do(&mut self, act: MapAct) {
        match act {
            MapAct::Pin(id) => self.map.pin = id.filter(|id| self.map.pin.as_ref() != Some(id)),
            MapAct::Unfold => self.map.open = !self.map.open,
            MapAct::Decide(id) if self.ask(&id).is_some() => {
                self.apply(Act::Go(Screen::Inbox));
                self.apply(Act::Item(id.clone()));
                self.map.back = Some(id);
            }
            // Answered or put off in this moment.
            MapAct::Decide(_) => {}
            MapAct::Back => {
                self.map.back = None;
                self.apply(Act::AccessTab(AccessTab::Map));
            }
        }
    }
    /// Whether the open question came from the map and is still the one on screen.
    pub fn from_map(&self) -> bool {
        let same = self.map.back.is_some() && self.map.back == self.item;
        same && self.screen == Screen::Inbox && self.open.is_none()
    }
    /// Somebody answered the question the map opened, here or in the browser: they go on where they
    /// were. Whoever went somewhere else by then stays there, and so does a reply that was broken off.
    pub(super) fn back_to_map(&mut self, open: Option<String>) {
        let busy = self.ov.is_some() || self.locked.is_some() || self.broken().is_some();
        if self.map.back.is_none() || busy {
            return;
        }
        if self.screen == Screen::Inbox && open.is_some_and(|id| self.ask(&id).is_none()) {
            self.map_do(MapAct::Back);
        } else if !self.from_map() {
            self.map.back = None;
        }
    }
    /// The question of the map that is open right now.
    pub(super) fn asked_from_map(&self) -> Option<String> {
        let open = self.map.back.clone().filter(|_| self.from_map());
        open.filter(|id| self.ask(id).is_some())
    }

    /// Compares what is on screen with what was. Whatever is new gets one light. True if there is one.
    pub(super) fn look_at_map(&mut self) -> bool {
        // What happened while nobody could look is no news on the next visit, and neither is what a
        // computer catches up on.
        if !self.sees_map() || self.offline {
            self.map.seen = None;
            self.map.keys_seen = false;
            self.map.access_seen = false;
            self.map.asked = None;
            self.map.lights.clear();
            if !self.on_map() {
                self.map.over = None;
                self.map.forget();
            }
            return false;
        }
        self.ask_for_signs();
        let world = self.world();
        let now = self.db.now();
        let there = |id: &String| world.spot(id).is_some() || world.road(id).is_some();
        self.map.pin.take_if(|id| !there(id));
        self.map.over.take_if(|id| !there(id));
        // The keys of the first answer were open before, and so were those after a failed one.
        let keys_before = std::mem::replace(&mut self.map.keys_seen, self.db.leases_read);
        let access = self.allowed.is_some() && !self.access_old;
        let access_before = std::mem::replace(&mut self.map.access_seen, access);
        let times = world.roads.iter().map(|r| (r.id.clone(), r.last));
        let Some(seen) = self.map.seen.replace(times.collect()) else {
            return false;
        };
        let fresh = |at: Option<DateTime<Utc>>| at.is_some_and(|t| now - t < NEWS);
        let news: Vec<(&str, bool)> = world
            .roads
            .iter()
            .filter_map(|r| {
                let opens = matches!(r.gate, Gate::Open { .. });
                let known = match r.given() {
                    true => access_before && self.map.access_seen,
                    false => !opens || keys_before && self.map.keys_seen,
                };
                if !known {
                    return None;
                }
                let new = match seen.get(&r.id) {
                    None => opens || r.waits() || fresh(r.last),
                    Some(before) => r.last > *before && fresh(r.last),
                };
                let first = opens && !seen.contains_key(&r.id);
                // One after the other: while something runs here only the time starts again.
                let free = self.map.lights.iter().all(|l| l.road != r.id);
                (new && free).then_some((&*r.id, first))
            })
            .collect();
        if news.is_empty() || self.map.still.get() || self.narrow() {
            return false;
        }
        let plan = self.map_plan();
        let mut added = vec![];
        for (road, opens) in news {
            let Some(lane) = plan.lanes.iter().find(|l| l.road == road) else {
                continue;
            };
            let (runs, seconds) = if opens {
                (Runs::Opens, crate::views::motion::OPENS)
            } else {
                let (tail, seconds) = crate::views::motion::light(lane.path.len);
                (Runs::Along(tail), seconds)
            };
            self.map.count += 1;
            let id = self.map.count;
            added.push((seconds, id));
            self.map.lights.push(Light {
                road: road.into(),
                id,
                runs,
            });
        }
        for (seconds, id) in &added {
            self.after(f64::from(*seconds), Timer::Light(*id));
        }
        !added.is_empty()
    }
    pub(super) fn light_out(&mut self, id: u64) -> bool {
        let before = self.map.lights.len();
        self.map.lights.retain(|l| l.id != id);
        before != self.map.lights.len()
    }
    /// The seconds until something on the list or the map says something else, or somebody has to be
    /// asked for a sign. Nothing while nobody looks.
    pub(super) fn map_turns(&self) -> Option<f64> {
        if self.screen != Screen::Access || self.unseen() {
            return None;
        }
        let next = if self.on_map() {
            let ask = self.signs_due().filter(|_| !self.offline);
            self.world().until.into_iter().chain(ask).min()?
        } else {
            crate::map::turns(self.things(), self.db.now())?
        };
        let wait = (next - self.db.now()).num_milliseconds().max(0);
        // A little later, so that it has happened.
        Some(wait as f64 / 1000.0 + 0.05)
    }
    /// When the worker should ask who still gives signs.
    fn signs_due(&self) -> Option<DateTime<Utc>> {
        self.live.as_ref()?;
        let agents = self.db.agents.iter();
        let agents = agents.filter(|a| a.state != crate::model::AgentState::Idle);
        let signs = agents.filter_map(|a| a.seen);
        let signs = signs.chain(self.db.handed.iter().filter_map(|h| h.seen));
        let due = signs.min()? + ASK;
        Some(self.map.asked.map_or(due, |at| due.max(at + AGAIN)))
    }
    /// Whoever opens the map wants to know at once. After that, whenever a sign gets old.
    fn ask_for_signs(&mut self) {
        let now = self.db.now();
        let due = self.map.asked.is_none() || self.signs_due().is_some_and(|t| t <= now);
        if let Some(live) = self.live.as_mut().filter(|_| due) {
            live.signs();
            self.map.asked = Some(now);
        }
    }
    /// An arrow key on the map. The focus goes along, so Enter presses what it stands on.
    pub fn map_arrow(&mut self, by: [i32; 2], tx: &mut Tx) {
        let world = self.world();
        let next = if self.narrow() {
            let roads: Vec<&str> = world.roads.iter().map(|r| &*r.id).collect();
            let at = roads.iter().position(|r| tx.focused() == Some(*r));
            let last = roads.len().saturating_sub(1) as i32;
            let to = at.map_or(0, |n| (n as i32 + by[1]).clamp(0, last));
            roads.get(to as usize).map(|r| r.to_string())
        } else {
            self.map_plan().next(tx.focused(), by)
        };
        if let Some(next) = next {
            tx.instant();
            tx.scroll_into_view(next.clone());
            tx.focus(next, true);
        }
    }
}
