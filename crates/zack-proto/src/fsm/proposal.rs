use super::{Context, after};
use crate::{ErrorCode, ErrorCode::*, Id, ProposalKind, ProposalState, Rev, Time};
use chrono::Duration;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub kind: ProposalKind,
    pub state: ProposalState,
    pub reviewer: Id,
    pub base_rev: Rev,
    pub expires_at: Time,
}
#[derive(Debug, Clone, Copy)]
pub enum Event {
    Submit { kind: ProposalKind, reviewer: Id },
    Approve,
    Reject,
    Sweep,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Freeze,
    CreateIssue,
    ApplyFrozen,
    CloseCard,
}
#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    pub auth: Context,
    pub target_rev: Rev,
    pub evidence: Option<bool>,
    pub author_is_agent: bool,
}
pub fn step(state: Option<State>, event: Event, c: Ctx) -> Result<(State, Vec<Effect>), ErrorCode> {
    use Event::*;
    use ProposalState::*;
    c.auth.check()?;
    let evidence = c.evidence != Some(false) && (!c.author_is_agent || c.evidence == Some(true));
    let Some(mut s) = state else {
        let Submit { kind, reviewer } = event else {
            return Err(InvalidTransition);
        };
        if !evidence
            || (!c.auth.human && c.evidence != Some(true))
            || kind == ProposalKind::Draft && c.target_rev != Rev::ZERO
        {
            return Err(InvalidInput);
        }
        return Ok((
            State {
                kind,
                state: Pending,
                reviewer,
                base_rev: c.target_rev,
                expires_at: after(c.auth.now, Duration::hours(168))?,
            },
            vec![Effect::Freeze],
        ));
    };
    if s.state != Pending {
        return Err(InvalidTransition);
    }
    let mut effects = vec![Effect::CloseCard];
    let due = c.auth.now >= s.expires_at;
    s.state = match event {
        Sweep if due => ProposalState::Expired,
        Approve | Reject => {
            if !c.auth.human || c.auth.actor != s.reviewer {
                return Err(Forbidden);
            }
            if due {
                return Err(ErrorCode::Expired);
            }
            if matches!(event, Reject) {
                Rejected
            } else {
                if s.base_rev != c.target_rev {
                    return Err(StaleRevision);
                }
                if !evidence {
                    return Err(InvalidInput);
                }
                effects.push(if s.kind == ProposalKind::Draft {
                    Effect::CreateIssue
                } else {
                    Effect::ApplyFrozen
                });
                Accepted
            }
        }
        _ => return Err(InvalidTransition),
    };
    Ok((s, effects))
}
