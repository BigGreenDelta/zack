use super::after;
use crate::{ErrorCode, ErrorCode::*, Time};
use chrono::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Pending {
        deadline: Time,
    },
    Authorized {
        deadline: Time,
    },
    Denied,
    Expired,
    Revoked,
    Active {
        generation: u64,
        grace_until: Option<Time>,
        deadline: Time,
    },
}
#[derive(Debug, Clone, Copy)]
pub enum Event {
    Begin,
    Confirm,
    Deny,
    Consume,
    Refresh(u64),
    Logout,
    Disable,
    Sweep,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    IssueFamily,
    Rotate,
    ReplaySuccessor,
    EraseReplay,
    InvalidateConnection,
}
#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    pub now: Time,
    pub human_authorized: bool,
    pub client_bound: bool,
    pub pkce_valid: bool,
    pub proof_valid: bool,
    pub token_verified: bool,
    pub disabled: bool,
}
pub fn step(state: Option<State>, event: Event, c: Ctx) -> Result<(State, Vec<Effect>), ErrorCode> {
    use Effect::*;
    use Event::*;
    use State::{Active, Authorized, Denied, Pending, Revoked};
    let now = c.now;
    let bound = c.client_bound && c.proof_valid;
    let end = || vec![EraseReplay, InvalidateConnection];
    match (state, event) {
        (None, Begin) => {
            if !bound || !c.pkce_valid {
                return Err(InvalidInput);
            }
            Ok((
                Pending {
                    deadline: after(now, Duration::minutes(10))?,
                },
                vec![],
            ))
        }
        (Some(Pending { deadline } | Authorized { deadline }), Sweep) if now >= deadline => {
            Ok((State::Expired, vec![]))
        }
        (Some(Pending { deadline }), Confirm | Deny) => {
            if !c.human_authorized {
                return Err(Forbidden);
            }
            if now >= deadline {
                return Err(Expired);
            }
            Ok((
                if matches!(event, Confirm) {
                    Authorized { deadline }
                } else {
                    Denied
                },
                vec![],
            ))
        }
        (Some(Authorized { deadline }), Consume) => {
            if now >= deadline {
                return Err(Expired);
            }
            if !bound || !c.pkce_valid || c.disabled {
                return Err(Unauthenticated);
            }
            Ok((
                Active {
                    generation: 0,
                    grace_until: None,
                    deadline: after(now, Duration::days(30))?,
                },
                vec![IssueFamily],
            ))
        }
        (
            Some(Active {
                generation,
                grace_until,
                deadline,
            }),
            event,
        ) => {
            if matches!(event, Refresh(_) | Logout) && (!bound || !c.token_verified) {
                return Err(Unauthenticated);
            }
            match event {
                Sweep | Refresh(_) if now >= deadline => Ok((State::Expired, end())),
                Logout => Ok((Revoked, end())),
                Disable | Refresh(_) if c.disabled => Ok((Revoked, end())),
                Sweep if grace_until.is_some_and(|t| t <= now) => Ok((
                    Active {
                        generation,
                        grace_until: None,
                        deadline,
                    },
                    vec![EraseReplay],
                )),
                Refresh(g) if g > generation => Err(Unauthenticated),
                Refresh(g) if grace_until.is_some_and(|t| now < t) && generation - g <= 1 => Ok((
                    Active {
                        generation,
                        grace_until,
                        deadline,
                    },
                    vec![ReplaySuccessor],
                )),
                Refresh(g) if g == generation => Ok((
                    Active {
                        generation: g.checked_add(1).ok_or(InvalidTransition)?,
                        grace_until: Some(after(now, Duration::seconds(30))?),
                        deadline,
                    },
                    vec![Rotate],
                )),
                Refresh(_) => Ok((Revoked, end())),
                _ => Err(InvalidTransition),
            }
        }
        _ => Err(InvalidTransition),
    }
}
