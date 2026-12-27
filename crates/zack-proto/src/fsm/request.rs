use super::Context;
use crate::{ErrorCode, Form, Id, RequestKind, RequestState, Time};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub kind: RequestKind,
    pub state: RequestState,
    pub requester: Id,
    pub target: Option<Id>,
    pub claimant: Option<Id>,
    pub deadline: Option<Time>,
    pub fallback: bool,
    pub form: Option<Form>,
}
#[derive(Debug, Clone, Copy)]
pub enum Event {
    Open {
        kind: RequestKind,
        target: Option<Id>,
        deadline: Option<Time>,
        fallback: bool,
        form: Option<Form>,
    },
    Claim,
    Approve,
    Reject,
    Answer,
    Progress,
    Takeover,
    Deliver(Form),
    KeyGrant(bool),
    Stop,
    Sweep,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Address,
    NotifyEligible,
    NotifyRequester,
    ReceivingOwnerCard,
    Release,
    Progress,
    OpenChild,
    CloseChildren,
    Apply,
    Invalidate,
    WithdrawCards,
    StoreOutcome,
}
#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    pub auth: Context,
    pub target_human: bool,
    pub parent_released: bool,
    pub has_capability: bool,
    pub eligible: bool,
    pub auto_release: bool,
    pub receiving_owner: bool,
    pub requester_owner: bool,
    pub pending_child: bool,
    pub proof_valid: bool,
    pub batch_validated: bool,
}
pub fn step(state: Option<State>, event: Event, c: Ctx) -> Result<(State, Vec<Effect>), ErrorCode> {
    use ErrorCode::{Forbidden, InvalidInput, InvalidTransition};
    use Event::*;
    use RequestKind::{Approval, Ask, Handoff, Key, Takeover as Child};
    use RequestState::*;
    c.auth.check()?;
    let actor = c.auth.actor;
    let Some(mut s) = state else {
        let Event::Open {
            kind,
            target,
            deadline,
            fallback,
            form,
        } = event
        else {
            return Err(InvalidTransition);
        };
        if (kind == Child) != deadline.is_none()
            || deadline.is_some_and(|d| d <= c.auth.now)
            || fallback && kind != Ask
            || (kind == Handoff) != form.is_some()
        {
            return Err(InvalidInput);
        }
        if kind == Child && !c.parent_released {
            return Err(InvalidTransition);
        }
        if kind == Handoff {
            if target.is_none() && !c.has_capability {
                return Err(InvalidInput);
            }
        } else if target.is_none() || !c.target_human {
            return Err(Forbidden);
        }
        let (status, effect) = if kind == Handoff {
            (RequestState::Open, Effect::NotifyEligible)
        } else {
            (Pending, Effect::Address)
        };
        return Ok((
            State {
                kind,
                state: status,
                requester: actor,
                target,
                claimant: None,
                deadline,
                fallback,
                form,
            },
            vec![effect],
        ));
    };
    let live = matches!(
        s.state,
        RequestState::Open | Pending | PendingRelease | Released
    );
    let due = live && s.deadline.is_some_and(|d| c.auth.now >= d);
    if due && !matches!(event, Sweep) {
        return Err(ErrorCode::Expired);
    }
    let recipient = c.auth.human && s.target == Some(actor);
    let stop_authorized = actor == s.requester || c.requester_owner;
    let notify = || vec![Effect::StoreOutcome, Effect::NotifyRequester];
    let (next, effects) = match (s.kind, s.state, event) {
        (Ask, Pending, Sweep) if due => (if s.fallback { Fallback } else { Expired }, notify()),
        (Ask, Pending | Fallback, Answer) => {
            if !recipient {
                return Err(Forbidden);
            }
            (Answered, notify())
        }
        (Child, Pending, Approve | Reject) => {
            if !recipient {
                return Err(Forbidden);
            }
            if !c.parent_released {
                return Err(InvalidTransition);
            }
            (
                if matches!(event, Approve) {
                    Answered
                } else {
                    Rejected
                },
                notify(),
            )
        }
        (Handoff, RequestState::Open, Claim) => {
            if !c.eligible || s.target.is_some_and(|t| t != actor) {
                return Err(Forbidden);
            }
            s.claimant = Some(actor);
            if c.auto_release {
                (Released, vec![Effect::Release])
            } else {
                (PendingRelease, vec![Effect::ReceivingOwnerCard])
            }
        }
        (Handoff, PendingRelease, Approve | Reject) => {
            if !c.auth.human || !c.receiving_owner {
                return Err(Forbidden);
            }
            if matches!(event, Approve) {
                (Released, vec![Effect::Release])
            } else {
                (Rejected, notify())
            }
        }
        (Handoff, Released, Progress | Takeover | Deliver(_)) => {
            if s.claimant != Some(actor) {
                return Err(Forbidden);
            }
            match event {
                Progress => (Released, vec![Effect::Progress]),
                Takeover if !c.pending_child => (Released, vec![Effect::OpenChild]),
                Deliver(form) if !c.pending_child && Some(form) == s.form && c.proof_valid => {
                    (Delivered, notify())
                }
                _ => return Err(InvalidTransition),
            }
        }
        (Approval, Pending, Approve | Reject) => {
            if !recipient {
                return Err(Forbidden);
            }
            if matches!(event, Approve) {
                (Approved, vec![Effect::Apply, Effect::NotifyRequester])
            } else {
                (Rejected, notify())
            }
        }
        (Key, Pending, KeyGrant(accepted)) => {
            if !recipient || !c.batch_validated {
                return Err(Forbidden);
            }
            (if accepted { Approved } else { Rejected }, notify())
        }
        (Handoff | Approval | Key, _, Sweep) if due => (
            Expired,
            vec![
                Effect::WithdrawCards,
                Effect::CloseChildren,
                Effect::NotifyRequester,
            ],
        ),
        (_, _, Stop) if live => {
            if !stop_authorized {
                return Err(Forbidden);
            }
            (
                Withdrawn,
                vec![Effect::WithdrawCards, Effect::CloseChildren],
            )
        }
        (Key, Approved, Stop) | (Handoff, Delivered, Stop)
            if s.kind == Key || s.form == Some(Form::Credential) =>
        {
            if !stop_authorized {
                return Err(Forbidden);
            }
            (Revoked, vec![Effect::Invalidate])
        }
        _ => return Err(InvalidTransition),
    };
    s.state = next;
    Ok((s, effects))
}
