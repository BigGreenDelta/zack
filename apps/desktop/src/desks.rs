//! Who sits where: what every person and agent is doing right now, as the desks under the page
//! and the team room draw it. The same rules as `packages/core/src/desks.ts`; both run the cases
//! in `packages/core/test/desks.cases.json`.

use crate::api::{Actor, Snapshot, Status, Task, parse_time};
use chrono::{DateTime, TimeDelta, Utc};
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeskState {
    /// Gives work to another agent, and it waits for your release.
    Hands,
    /// Stands still until you act (a question, a release, a task of yours).
    Asks,
    /// A started task that moved lately, or a running timer.
    Works,
    /// Everything started is blocked, but not by you.
    Waits,
    /// None of it.
    Idle,
}

impl DeskState {
    fn rank(self) -> u8 {
        match self {
            Self::Hands | Self::Asks => 0,
            Self::Works => 1,
            Self::Waits => 2,
            Self::Idle => 3,
        }
    }
}

/// A card of my pile that somebody is stopped on, in the pile's order.
#[derive(Clone, Debug, Default)]
pub struct DeskCard {
    pub key: String,
    pub from: Option<String>,
    pub task: Option<u32>,
    /// The agent a hand-over goes to once released.
    pub to: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desk {
    pub handle: String,
    pub state: DeskState,
    /// The task the state is about.
    pub task: Option<u32>,
    /// The card of mine that releases it.
    pub card: Option<String>,
    /// Who gets the hand-over.
    pub to: Option<String>,
}

impl Desk {
    fn new(handle: &str, state: DeskState, task: Option<u32>) -> Self {
        Self { handle: handle.into(), state, task, card: None, to: None }
    }

    /// It stands still until you act.
    pub fn needs_you(&self) -> bool {
        matches!(self.state, DeskState::Hands | DeskState::Asks)
    }
}

/// A started task that did not move for this long is not "being worked on".
fn fresh_hours(actor: &Actor) -> i64 {
    if actor.agent() { 24 } else { 72 }
}

pub fn holds(task: &Task, actor: &Actor) -> bool {
    task.assignee.as_deref() == Some(actor.handle.as_str())
        || (task.assignee_id.is_some() && task.assignee_id.as_deref() == Some(actor.id.as_str()))
}

fn open(task: &Task) -> bool {
    matches!(task.status, Status::Todo | Status::Doing | Status::Review)
}

pub fn desks(me: &Actor, actors: &[&Actor], tasks: &[Task], cards: &[DeskCard], now: DateTime<Utc>) -> Vec<Desk> {
    let updated = |task: &Task| task.updated_at.as_deref().and_then(parse_time).map(|at| at.with_timezone(&Utc));
    let mine: Vec<u32> = tasks.iter().filter(|task| holds(task, me) && open(task)).map(|task| task.num).collect();
    actors
        .iter()
        .filter(|actor| actor.handle != me.handle)
        .map(|actor| {
            let handle = actor.handle.as_str();
            if let Some(card) = cards.iter().find(|card| card.from.as_deref() == Some(handle) && card.to.is_some()) {
                return Desk { card: Some(card.key.clone()), to: card.to.clone(), ..Desk::new(handle, DeskState::Hands, card.task) };
            }
            // The one a hand-over goes to waits as much as the one who asks.
            if let Some(card) = cards.iter().find(|card| card.to.as_deref() == Some(handle) || card.from.as_deref() == Some(handle)) {
                return Desk { card: Some(card.key.clone()), ..Desk::new(handle, DeskState::Asks, card.task) };
            }
            let mut own: Vec<&Task> = tasks.iter().filter(|task| holds(task, actor) && open(task)).collect();
            own.sort_by_key(|task| Reverse(updated(task)));
            if let Some(task) = own.iter().find(|task| task.blocked_by.iter().any(|num| mine.contains(num))) {
                return Desk::new(handle, DeskState::Asks, Some(task.num));
            }
            if let Some(task) = tasks.iter().find(|task| task.timing.iter().any(|who| who == handle)) {
                return Desk::new(handle, DeskState::Works, Some(task.num));
            }
            let since = now - TimeDelta::hours(fresh_hours(actor));
            if let Some(task) = own.iter().find(|task| {
                task.status == Status::Doing && !task.stuck() && updated(task).is_some_and(|at| at >= since)
            }) {
                return Desk::new(handle, DeskState::Works, Some(task.num));
            }
            match own.iter().find(|task| task.stuck()) {
                Some(task) => Desk::new(handle, DeskState::Waits, Some(task.num)),
                None => Desk::new(handle, DeskState::Idle, None),
            }
        })
        .collect()
}

/// The order of the desks. People keep their place (by name), so you find them without looking.
/// Agents come in the order of what they do, and whoever gets a hand-over sits right beside the
/// one who gives it.
pub fn order(list: Vec<Desk>, actors: &[&Actor]) -> Vec<Desk> {
    let actor = |desk: &Desk| actors.iter().find(|actor| actor.handle == desk.handle);
    let name = |desk: &Desk| {
        actor(desk).map(|a| a.name.as_str()).filter(|name| !name.is_empty()).unwrap_or(&desk.handle).to_lowercase()
    };
    let (mut agents, mut people): (Vec<Desk>, Vec<Desk>) =
        list.into_iter().partition(|desk| actor(desk).is_some_and(|a| a.agent()));
    people.sort_by_key(&name);
    agents.sort_by_key(|desk| (desk.state.rank(), name(desk)));
    let givers: Vec<(String, String)> = agents
        .iter()
        .filter(|desk| desk.state == DeskState::Hands)
        .filter_map(|desk| Some((desk.handle.clone(), desk.to.clone()?)))
        .collect();
    for (giver, taker) in givers {
        let Some(from) = agents.iter().position(|desk| desk.handle == taker) else { continue };
        let taker = agents.remove(from);
        let at = agents.iter().position(|desk| desk.handle == giver).map_or(0, |at| at + 1);
        agents.insert(at, taker);
    }
    people.extend(agents);
    people
}

/// The people and agents of the workspace who have a desk.
pub fn actors(data: &Snapshot) -> Vec<&Actor> {
    data.actors.iter().filter(|actor| actor.disabled_at.is_none()).collect()
}

impl crate::State {
    /// The cards of my pile somebody is stopped on, as the pile shows them.
    pub fn desk_cards(&self) -> Vec<DeskCard> {
        let me = self.model.data.as_ref().map(|data| data.me.id.as_str()).unwrap_or_default();
        self.model
            .inbox()
            .into_iter()
            .filter(|item| crate::requests::waiting(item))
            .map(|item| DeskCard {
                key: item.id.clone(),
                from: item.request.as_ref().and_then(|r| r.from.clone()).or_else(|| item.from.clone()),
                task: item.request.as_ref().and_then(|r| r.task).or_else(|| item.task.as_ref().map(|t| t.num)),
                to: item.request.as_ref().and_then(|r| r.release_to(me)).map(str::to_string),
            })
            .collect()
    }

    /// Every desk but mine, in the order they stand.
    pub fn desks(&self) -> Vec<Desk> {
        let Some(data) = &self.model.data else { return Vec::new() };
        let actors = actors(data);
        let mut list = desks(&data.me, &actors, &data.tasks, &self.desk_cards(), Utc::now());
        // A parcel on its way keeps its two ends side by side until it has arrived.
        let sent = self.team.released.as_ref().and_then(|(from, to, _)| {
            let desk = list.iter_mut().find(|desk| desk.handle == *from && desk.state != DeskState::Hands)?;
            let was = desk.clone();
            (desk.state, desk.to) = (DeskState::Hands, Some(to.clone()));
            Some(was)
        });
        let mut list = order(list, &actors);
        if let Some(was) = sent
            && let Some(desk) = list.iter_mut().find(|desk| desk.handle == was.handle)
        {
            *desk = was;
        }
        self.keep_seats(&mut list);
        list
    }

    /// In the room everybody keeps the desk they had when the door opened, whatever they do
    /// meanwhile; only a new hand-over, whose two ends have to sit together, moves people.
    fn keep_seats(&self, list: &mut [Desk]) {
        if self.model.screen != crate::Screen::Team || self.team.seats.is_empty() {
            return;
        }
        let place = |desk: &Desk| self.team.seats.iter().position(|handle| *handle == desk.handle).unwrap_or(usize::MAX);
        let mut seated = list.to_vec();
        seated.sort_by_key(place);
        let together = seated.iter().enumerate().filter(|(_, desk)| desk.state == DeskState::Hands).all(|(at, desk)| {
            let to = desk.to.as_deref().unwrap_or_default();
            seated.get(at + 1).is_some_and(|next| next.handle == to) || !list.iter().any(|desk| desk.handle == to)
        });
        // People before agents, also when somebody new came in.
        if together && seated.iter().map(|desk| self.agent(&desk.handle)).is_sorted() {
            list.clone_from_slice(&seated);
        }
    }

    pub fn agent(&self, handle: &str) -> bool {
        self.model.data.as_ref().and_then(|data| data.actor(None, Some(handle))).is_some_and(|actor| actor.agent())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn text(value: &Value) -> Option<String> {
        value.as_str().map(str::to_string)
    }

    fn num(value: &Value) -> Option<u32> {
        value.as_u64().map(|num| num as u32)
    }

    #[test]
    fn every_shared_case_seats_everyone_as_the_web_does() {
        let file: Value = serde_json::from_str(include_str!("../../../packages/core/test/desks.cases.json")).unwrap();
        let actors: Vec<Actor> = file["actors"].as_array().unwrap().iter().map(|actor| Actor {
            id: format!("id-{}", actor["handle"].as_str().unwrap()),
            handle: text(&actor["handle"]).unwrap(),
            name: text(&actor["name"]).unwrap_or_default(),
            kind: text(&actor["kind"]).unwrap(),
            ..Actor::default()
        }).collect();
        let actors: Vec<&Actor> = actors.iter().collect();
        let me = *actors.iter().find(|actor| file["me"] == actor.handle.as_str()).unwrap();
        let now = parse_time(file["now"].as_str().unwrap()).unwrap().with_timezone(&Utc);
        let cases = file["cases"].as_array().unwrap();
        assert!(cases.len() >= 6);
        for case in cases {
            let tasks: Vec<Task> = case["tasks"].as_array().unwrap().iter().map(|task| Task {
                num: num(&task["num"]).unwrap(),
                status: serde_json::from_value(task["status"].clone()).unwrap(),
                assignee: text(&task["assignee"]),
                blocker: text(&task["blocker"]),
                blocked_by: task["blockedBy"].as_array().into_iter().flatten().filter_map(num).collect(),
                timing: task["timing"].as_array().into_iter().flatten().filter_map(text).collect(),
                updated_at: text(&task["updatedAt"]),
                ..Task::default()
            }).collect();
            let cards: Vec<DeskCard> = case["cards"].as_array().unwrap().iter().map(|card| DeskCard {
                key: text(&card["key"]).unwrap(),
                from: text(&card["from"]),
                task: num(&card["task"]),
                to: text(&card["to"]),
            }).collect();
            let state = |value: &Value| match value.as_str().unwrap() {
                "hands" => DeskState::Hands,
                "asks" => DeskState::Asks,
                "works" => DeskState::Works,
                "waits" => DeskState::Waits,
                _ => DeskState::Idle,
            };
            let want: Vec<Desk> = case["desks"].as_array().unwrap().iter().map(|desk| Desk {
                handle: text(&desk["handle"]).unwrap(),
                state: state(&desk["state"]),
                task: num(&desk["task"]),
                card: text(&desk["card"]),
                to: text(&desk["to"]),
            }).collect();
            assert_eq!(order(desks(me, &actors, &tasks, &cards, now), &actors), want, "{}", case["name"]);
        }
    }
}
