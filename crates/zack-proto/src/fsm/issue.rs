use super::{Context, after};
use crate::{ErrorCode, ErrorCode::*, Id, Status, Time};
use chrono::Duration;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub status: Status,
    pub expires_at: Option<Time>,
}
#[derive(Debug, Clone, Copy)]
pub enum Event {
    Create,
    Move(Status),
    Finish,
    Cancel,
    Reopen,
    RenewBacklog,
    Sweep,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    AllocateNumber,
    RecordProof,
    NotifyOwnerWithUndo,
}
#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    pub auth: Context,
    pub owner: Id,
    pub review_required: bool,
    pub blocked: bool,
    /// None means no proof. Some(false) means the source, note or quote failed validation.
    pub proof: Option<bool>,
}
fn is_open(s: Status) -> bool {
    !matches!(s, Status::Done | Status::Canceled)
}
/// What somebody asks for who wants the issue in the status `to`.
pub fn toward(from: Status, to: Status) -> Event {
    match to {
        Status::Todo if !is_open(from) => Event::Reopen,
        Status::Done => Event::Finish,
        Status::Canceled => Event::Cancel,
        to => Event::Move(to),
    }
}
/// Whether a person who may change the issue can put it there. For what offers the steps: the same
/// rule as in [`step`], without what only the server knows.
pub fn takes(from: Status, to: Status, blocked: bool) -> bool {
    let (actor, rev) = (Id::default(), Default::default());
    let auth = Context {
        now: Time::default(),
        actor,
        human: true,
        authorized: true,
        expected: rev,
        current: rev,
    };
    let ctx = Ctx {
        auth,
        owner: actor,
        review_required: false,
        blocked,
        proof: None,
    };
    let state = State {
        status: from,
        expires_at: None,
    };
    step(Some(state), toward(from, to), ctx).is_ok()
}
pub fn step(state: Option<State>, event: Event, c: Ctx) -> Result<(State, Vec<Effect>), ErrorCode> {
    use Event::*;
    use Status::*;
    c.auth.check()?;
    if c.proof == Some(false) {
        return Err(InvalidInput);
    }
    let (status, effects) = match (state.map(|s| s.status), event) {
        (None, Create) => (Triage, vec![Effect::AllocateNumber]),
        (Some(s), Move(t)) if is_open(s) && is_open(t) && s != t => {
            if t == InProgress && c.blocked {
                return Err(InvalidTransition);
            }
            (t, vec![])
        }
        (Some(s), Finish) if is_open(s) => {
            if c.review_required && (!c.auth.human || s != InReview) {
                return Err(InvalidTransition);
            }
            if !c.auth.human && c.proof != Some(true) {
                return Err(InvalidInput);
            }
            (Done, vec![Effect::RecordProof])
        }
        (Some(s), Cancel) if is_open(s) => (Canceled, vec![]),
        (Some(Done | Canceled), Reopen) => (Todo, vec![]),
        (Some(Backlog), RenewBacklog) => {
            if c.auth.actor != c.owner {
                return Err(Forbidden);
            }
            (Backlog, vec![])
        }
        (Some(Backlog), Sweep) if state.unwrap().expires_at.is_some_and(|t| t <= c.auth.now) => {
            (Canceled, vec![Effect::NotifyOwnerWithUndo])
        }
        _ => return Err(InvalidTransition),
    };
    let expires_at = if status == Backlog {
        Some(after(c.auth.now, Duration::hours(168))?)
    } else {
        None
    };
    Ok((State { status, expires_at }, effects))
}

/// Pass only edges of the same directed relation (parent, blocks or duplicate).
pub fn check_cycle(
    from: Id,
    to: Id,
    edges: impl IntoIterator<Item = (Id, Id)>,
) -> Result<(), ErrorCode> {
    let mut graph = HashMap::<Id, Vec<Id>>::new();
    for (a, b) in edges {
        graph.entry(a).or_default().push(b)
    }
    let mut seen = HashSet::new();
    let mut stack = vec![to];
    while let Some(node) = stack.pop() {
        if node == from {
            return Err(InvalidTransition);
        }
        if seen.insert(node) {
            stack.extend(graph.remove(&node).unwrap_or_default());
        }
    }
    Ok(())
}
pub fn relates(a: Id, b: Id) -> Result<(Id, Id), ErrorCode> {
    if a == b {
        return Err(InvalidTransition);
    }
    Ok((a.min(b), a.max(b)))
}
