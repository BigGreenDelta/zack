pub fn valid_refs(refs: &[crate::KeyRef]) -> bool {
    (1..=100).contains(&refs.len())
        && refs.iter().all(|v| v.version > crate::Rev::ZERO)
        && refs
            .iter()
            .map(|r| &r.r#ref)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            == refs.len()
}

use super::{Context, after};
use crate::{
    BatchState, ErrorCode, ErrorCode::*, Id, KeyRequestInput, LeaseState, Minutes, Target, Time,
};
use chrono::Duration;
use hmac::{Hmac, Mac};
use sha2::Sha256;

/// The caller connection and receipt key are the DB lookup key, never the requested target.
pub fn digest(key: &[u8; 32], input: &KeyRequestInput) -> Result<[u8; 32], ErrorCode> {
    if !valid_refs(&input.refs) {
        return Err(InvalidInput);
    }
    let mut refs = input.refs.clone();
    refs.sort();
    let base = (
        "key.request",
        refs,
        input.target,
        input.minutes,
        &input.reason,
        input.issue,
    );
    // Requests that show nothing new keep the digest they always had.
    let bytes = if input.show {
        serde_json::to_vec(&("key.request.show", base))
    } else {
        serde_json::to_vec(&base)
    }
    .map_err(|_| InvalidInput)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(|_| InvalidInput)?;
    mac.update(&bytes);
    Ok(mac.finalize().into_bytes().into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Batch {
        state: BatchState,
        target: Target,
        minutes: Minutes,
        deadline: Time,
    },
    Lease {
        state: LeaseState,
        target: Target,
        root: bool,
        expires_at: Time,
    },
}
#[derive(Debug, Clone, Copy)]
pub enum Event {
    Request { target: Target, minutes: Minutes },
    Approve { target: Target, minutes: Minutes },
    Reject,
    Revoke,
    Sweep,
    Grant(Target),
    Extend(Target, Minutes),
    Redeem,
    Invalidate,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    OpenCard,
    CloseCard,
    Root(State),
    Child(State),
    StampUseAndRelease,
    EndChildren,
    EndBatch,
}
#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    pub auth: Context,
    pub connection: Id,
    pub approver: bool,
    pub eligible: bool,
    pub versions_current: bool,
    pub root_valid: bool,
    pub connected: bool,
    pub target_already_active: bool,
}
fn duration(m: Minutes) -> Duration {
    Duration::minutes(u16::from(m).into())
}
pub fn step(state: Option<State>, event: Event, c: Ctx) -> Result<(State, Vec<Effect>), ErrorCode> {
    use Event::*;
    use State::*;
    c.auth.check()?;
    let now = c.auth.now;
    let review = c.auth.human && c.approver;
    let valid = || {
        if !c.versions_current {
            return Err(KeyChanged);
        }
        if !c.eligible {
            return Err(Forbidden);
        }
        Ok(())
    };
    match state {
        None => {
            let Request { target, minutes } = event else {
                return Err(InvalidTransition);
            };
            valid()?;
            Ok((
                Batch {
                    state: BatchState::Pending,
                    target,
                    minutes,
                    deadline: after(now, Duration::hours(24))?,
                },
                vec![Effect::OpenCard],
            ))
        }
        Some(Batch {
            state: BatchState::Pending,
            target,
            minutes,
            deadline,
        }) => {
            let mut effects = vec![Effect::CloseCard];
            if now >= deadline && !matches!(event, Sweep) {
                return Err(Expired);
            }
            let state = match event {
                Sweep if now >= deadline => BatchState::Expired,
                Revoke => BatchState::Revoked,
                Reject if review => BatchState::Rejected,
                Approve {
                    target: t,
                    minutes: m,
                } if review => {
                    if t != target {
                        return Err(TargetMismatch);
                    }
                    if m != minutes {
                        return Err(InvalidInput);
                    }
                    valid()?;
                    effects.push(Effect::Root(Lease {
                        state: LeaseState::Active,
                        target,
                        root: true,
                        expires_at: after(now, duration(minutes))?,
                    }));
                    BatchState::Approved
                }
                Approve { .. } | Reject => return Err(Forbidden),
                _ => return Err(InvalidTransition),
            };
            Ok((
                Batch {
                    state,
                    target,
                    minutes,
                    deadline,
                },
                effects,
            ))
        }
        // Match the storage layer: a different principal must not learn lease status.
        Some(Lease { target, .. })
            if matches!(event, Redeem)
                && (target.actor != c.auth.actor || target.connection != c.connection) =>
        {
            Err(TargetMismatch)
        }
        Some(Lease {
            state: LeaseState::Active,
            root,
            target,
            mut expires_at,
        }) => {
            let mut effects = vec![];
            if now >= expires_at && !matches!(event, Sweep) {
                return Err(Expired);
            }
            let state = match event {
                Sweep if now >= expires_at => LeaseState::Expired,
                Invalidate if !c.versions_current || !c.eligible || !c.root_valid => {
                    LeaseState::Revoked
                }
                Revoke => LeaseState::Revoked,
                Grant(t) if root => {
                    if !c.root_valid {
                        return Err(Forbidden);
                    }
                    if !review {
                        return Err(Forbidden);
                    }
                    if t == target || c.target_already_active {
                        return Err(InvalidTransition);
                    }
                    valid()?;
                    effects.push(Effect::Child(Lease {
                        state: LeaseState::Active,
                        target: t,
                        root: false,
                        expires_at,
                    }));
                    LeaseState::Active
                }
                Extend(t, m) if root => {
                    if !c.root_valid {
                        return Err(Forbidden);
                    }
                    if !review {
                        return Err(Forbidden);
                    }
                    if t != target {
                        return Err(TargetMismatch);
                    }
                    valid()?;
                    expires_at = after(expires_at, duration(m))?;
                    LeaseState::Active
                }
                Redeem => {
                    if !c.root_valid || !c.connected {
                        return Err(Forbidden);
                    }
                    valid()?;
                    effects.push(Effect::StampUseAndRelease);
                    LeaseState::Active
                }
                _ => return Err(InvalidTransition),
            };
            if root && state != LeaseState::Active {
                effects.extend([Effect::EndChildren, Effect::EndBatch])
            }
            Ok((
                Lease {
                    state,
                    root,
                    target,
                    expires_at,
                },
                effects,
            ))
        }
        _ => Err(InvalidTransition),
    }
}
