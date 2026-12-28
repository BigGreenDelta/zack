//! What the map remembers between two frames: what somebody points at, what it has already shown,
//! and the lights that are on their way.
use super::{Act, AgentTab, Screen, State, Timer};
use crate::map::{Gate, Plan, World};
use chrono::{DateTime, TimeDelta, Utc};
use rune::{Tween, Tx};
use std::cell::Cell;
use std::collections::HashMap;

/// News that comes later than this is history. It sets the time on its road and sends no light.
const NEWS: TimeDelta = TimeDelta::seconds(90);

#[derive(Default)]
pub struct Map {
    /// What the drawing had to lie in the last time. The keys and the lights go by the same plan.
    pub size: Cell<[f32; 2]>,
    /// The point or road under the pointer, and the one somebody pressed.
    pub over: Option<String>,
    pub pin: Option<String>,
    /// Quiet points stand in lines of their own.
    pub open: bool,
    /// The question that was opened from here. Once it is answered the map comes back.
    pub(super) back: Option<String>,
    /// The roads somebody has seen, and the time each one had. `None` before the first look.
    seen: Option<HashMap<String, Option<DateTime<Utc>>>>,
    pub lights: Vec<Light>,
    count: u64,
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
        self.screen == Screen::Agents && self.agent_tab == AgentTab::Map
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
            // Put off until later, so it lies in no list. Its issue has it.
            MapAct::Decide(id) => {
                let later = self.db.snoozed.iter().find(|a| a.id == id);
                if let Some(issue) = later.map(|a| a.issue.clone()).filter(|i| !i.is_empty()) {
                    self.apply(Act::Peek(issue));
                }
            }
            MapAct::Back => {
                self.map.back = None;
                self.apply(Act::Go(Screen::Agents));
                self.apply(Act::AgentTab(AgentTab::Map));
            }
        }
    }
    /// Whether the open question came from the map and is still the one on screen.
    pub fn from_map(&self) -> bool {
        let same = self.map.back.is_some() && self.map.back == self.item;
        same && self.screen == Screen::Inbox && self.open.is_none()
    }
    /// Somebody answered the question the map opened: they go on where they were. Whoever went
    /// somewhere else by then stays there.
    pub(super) fn back_to_map(&mut self, open: Option<String>) {
        if self.map.back.is_none() || self.ov.is_some() {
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
        if !self.on_map() || self.offline {
            self.map.seen = None;
            self.map.lights.clear();
            if !self.on_map() {
                self.map.over = None;
            }
            return false;
        }
        let world = World::of(&self.db);
        let now = self.db.now();
        let there = |id: &String| world.spot(id).is_some() || world.road(id).is_some();
        self.map.pin.take_if(|id| !there(id));
        self.map.over.take_if(|id| !there(id));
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
        if news.is_empty() || self.map.size.get()[0] < crate::map::NARROW {
            return false;
        }
        let plan = Plan::new(&world, self.map.size.get(), self.map.open);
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
    /// Whether a time stands on the map that will be another one in a minute.
    pub(super) fn map_ages(&self) -> bool {
        self.on_map()
            && World::of(&self.db)
                .roads
                .iter()
                .any(|r| r.last.is_some() || matches!(r.gate, Gate::Open { .. }))
    }
    /// An arrow key on the map. The focus goes along, so Enter presses what it stands on.
    pub fn map_arrow(&mut self, by: [i32; 2], tx: &mut Tx) {
        let world = World::of(&self.db);
        let plan = Plan::new(&world, self.map.size.get(), self.map.open);
        let next = if self.map.size.get()[0] < crate::map::NARROW {
            let roads: Vec<&str> = plan.lanes.iter().map(|l| &*l.road).collect();
            let at = roads.iter().position(|r| tx.focused() == Some(*r));
            let last = roads.len().saturating_sub(1) as i32;
            let to = at.map_or(0, |n| (n as i32 + by[1]).clamp(0, last));
            roads.get(to as usize).map(|r| r.to_string())
        } else {
            plan.next(tx.focused(), by)
        };
        if let Some(next) = next {
            tx.instant();
            tx.scroll_into_view(next.clone());
            tx.focus(next, true);
        }
    }
}
