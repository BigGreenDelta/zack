//! Exercise the real reducers. Err carries no effects, so only Ok can commit a step.
use chrono::Duration;
use tear_pbt::prelude::*;
use zack_proto::{
    fsm::{Context, issue, oauth, proposal, request, vault},
    *,
};

fn id(n: u128) -> Id {
    Id::from_u128(n)
}
fn auth() -> Context {
    Context {
        now: Time::UNIX_EPOCH,
        actor: id(1),
        human: true,
        authorized: true,
        expected: 1.into(),
        current: 1.into(),
    }
}
fn boundary(t: Time) -> [Time; 3] {
    [
        t - Duration::milliseconds(1),
        t,
        t + Duration::milliseconds(1),
    ]
}

#[tear_pbt::test]
fn directed_cycles() {
    // Every prefix is a DAG. Close a path of arbitrary length, then try the forward edge.
    property(gens::u32_range(1..=128), |_, n| {
        let edges = (0..n).map(|i| (id(i.into()), id(u128::from(i) + 1)));
        let last = id(n.into());
        assert_eq!(
            issue::check_cycle(last, id(0), edges.clone()),
            Err(ErrorCode::InvalidTransition)
        );
        assert!(issue::check_cycle(id(0), last, edges.clone()).is_ok());
        assert!(issue::check_cycle(last, last, edges).is_err());
        assert_eq!(issue::relates(last, id(0)), Ok((id(0), last)));
    })
    .runs(100)
    .check();
}

// A small operation alphabet makes repeated commands and conflicting decisions common.
// The second byte selects guard faults independently of the event.
fn traces(last: u8) -> Gen<Vec<(u8, u8)>> {
    gens::vec(
        gens::tuple((gens::u8_range(0..=last), gens::u8_range(0..=15))),
        1..=48,
    )
}

#[tear_pbt::test]
fn issue_traces() {
    use Status::*;
    use issue::{Effect, Event::*, State, step};
    let statuses = [Triage, Backlog, Todo, InProgress, InReview, Done, Canceled];
    let mut events = vec![Create, Finish, Cancel, Reopen, RenewBacklog, Sweep];
    events.extend(statuses.map(Move));
    property(traces(12), |_, ops| {
        let mut c = issue::Ctx {
            auth: auth(),
            owner: id(1),
            blocked: false,
            review_required: false,
            proof: None,
        };
        let week = Duration::days(7);
        let mut state = None;
        for (op, guard) in ops {
            c.auth.now += Duration::hours(12);
            c.auth.human = guard & 1 == 0;
            c.review_required = guard & 2 != 0;
            c.blocked = guard & 4 != 0;
            c.proof = match guard {
                15 => Some(false),
                8.. => Some(true),
                _ => None,
            };
            c.owner = if guard == 6 { id(2) } else { id(1) };
            // Probe every event against every state, then commit just the generated command.
            for from in std::iter::once(None).chain(statuses.map(Some)) {
                let prior = from.map(|status| State {
                    status,
                    expires_at: (status == Backlog).then_some(c.auth.now),
                });
                let closed = matches!(from, Some(Done | Canceled));
                let open = from.is_some() && !closed;
                for &e in &events {
                    let allowed = match e {
                        Create => from.is_none(),
                        Finish => {
                            open && (!c.review_required || (from == Some(InReview) && c.auth.human))
                                && (c.auth.human || c.proof == Some(true))
                        }
                        Cancel => open,
                        Reopen => closed,
                        RenewBacklog => from == Some(Backlog) && c.auth.actor == c.owner,
                        Sweep => from == Some(Backlog),
                        Move(t) => {
                            open && from != Some(t)
                                && !matches!(t, Done | Canceled)
                                && !(t == InProgress && c.blocked)
                        }
                    } && c.proof != Some(false);
                    assert_eq!(step(prior, e, c).is_ok(), allowed, "{prior:?} {e:?} {c:?}");
                }
            }
            let event = if state.is_none() {
                Create
            } else {
                events[op as usize]
            };
            if let Ok((next, effects)) = step(state, event, c) {
                let (status, expected) = match event {
                    Create => (Triage, vec![Effect::AllocateNumber]),
                    Finish => (Done, vec![Effect::RecordProof]),
                    Cancel => (Canceled, vec![]),
                    Reopen => (Todo, vec![]),
                    RenewBacklog => (Backlog, vec![]),
                    Move(t) => (t, vec![]),
                    Sweep => {
                        assert!(state.unwrap().expires_at.unwrap() <= c.auth.now);
                        (Canceled, vec![Effect::NotifyOwnerWithUndo])
                    }
                };
                assert_eq!(effects, expected);
                assert_eq!(
                    next,
                    State {
                        status,
                        expires_at: (status == Backlog).then_some(c.auth.now + week)
                    }
                );
                state = Some(next);
            }
        }
        c.proof = None;
        c.owner = c.auth.actor;
        let created = step(None, Create, c).unwrap().0;
        let backlog = step(Some(created), Move(Backlog), c).unwrap().0;
        c.auth.now += Duration::days(1);
        let renewed = step(Some(backlog), RenewBacklog, c).unwrap().0;
        for (s, deadline) in [
            (backlog, c.auth.now + Duration::days(6)),
            (renewed, c.auth.now + week),
        ] {
            assert_eq!(s.expires_at, Some(deadline));
            for now in boundary(deadline) {
                c.auth.now = now;
                let result = step(Some(s), Sweep, c);
                if now < deadline {
                    assert_eq!(result, Err(ErrorCode::InvalidTransition))
                } else {
                    assert_eq!(
                        result,
                        Ok((
                            State {
                                status: Canceled,
                                expires_at: None
                            },
                            vec![Effect::NotifyOwnerWithUndo]
                        ))
                    )
                }
            }
        }
    })
    .runs(100)
    .check();
}

#[tear_pbt::test]
fn proposal_traces() {
    use ProposalState::*;
    use proposal::{Effect::*, Event::*, step};
    property(traces(3), |_, ops| {
        for kind in [ProposalKind::Draft, ProposalKind::Suggestion] {
            let base = if kind == ProposalKind::Draft {
                Rev::ZERO
            } else {
                7.into()
            };
            let submit = Submit {
                kind,
                reviewer: id(1),
            };
            let mut c = proposal::Ctx {
                auth: auth(),
                target_rev: base,
                author_is_agent: true,
                evidence: Some(true),
            };
            let (pending, effects) = step(None, submit, c).unwrap();
            for decision in [Approve, Reject] {
                let agent = proposal::Ctx {
                    auth: Context {
                        human: false,
                        ..c.auth
                    },
                    ..c
                };
                assert_eq!(
                    step(Some(pending), decision, agent),
                    Err(ErrorCode::Forbidden)
                );
            }
            let stale = proposal::Ctx {
                target_rev: Rev::from(8),
                ..c
            };
            assert_eq!(
                step(Some(pending), Approve, stale),
                Err(ErrorCode::StaleRevision)
            );
            assert_eq!(effects, [Freeze]);
            assert_eq!(pending.expires_at, c.auth.now + Duration::days(7));
            assert_eq!(pending.base_rev, base);
            let mut s = pending;
            let mut applied = 0;
            let events = [submit, Approve, Reject, Sweep];
            for &(op, guard) in &ops {
                c.auth.now += Duration::days(1);
                c.auth.human = guard != 1;
                c.auth.actor = if guard == 2 { id(2) } else { id(1) };
                c.target_rev = if guard == 3 { 8.into() } else { base };
                c.evidence = match guard {
                    4 => None,
                    5 => Some(false),
                    _ => Some(true),
                };
                let event = events[op as usize];
                let result = step(Some(s), event, c);
                let due = c.auth.now >= pending.expires_at;
                let valid = s.state == Pending
                    && match event {
                        Sweep => due,
                        Submit { .. } => false,
                        Approve | Reject => {
                            !due && c.auth.human
                                && c.auth.actor == s.reviewer
                                && (matches!(event, Reject)
                                    || (c.target_rev == base && c.evidence == Some(true)))
                        }
                    };
                assert_eq!(result.is_ok(), valid);
                if let Ok((next, effects)) = result {
                    let mut expected = vec![CloseCard];
                    let status = match event {
                        Approve => {
                            applied += 1;
                            expected.push(if kind == ProposalKind::Draft {
                                CreateIssue
                            } else {
                                ApplyFrozen
                            });
                            Accepted
                        }
                        Reject => Rejected,
                        Sweep => Expired,
                        _ => unreachable!(),
                    };
                    assert_eq!(effects, expected);
                    assert_eq!(
                        next,
                        proposal::State {
                            state: status,
                            ..pending
                        }
                    );
                    s = next;
                }
                assert!(applied <= 1);
            }
            c = proposal::Ctx {
                auth: auth(),
                target_rev: base,
                author_is_agent: true,
                evidence: Some(true),
            };
            for now in boundary(pending.expires_at) {
                c.auth.now = now;
                let due = now >= pending.expires_at;
                for event in events {
                    for status in [Pending, Accepted, Expired, Rejected] {
                        let result = step(
                            Some(proposal::State {
                                state: status,
                                ..pending
                            }),
                            event,
                            c,
                        );
                        assert_eq!(
                            result.is_ok(),
                            status == Pending
                                && match event {
                                    Sweep => due,
                                    Submit { .. } => false,
                                    _ => !due,
                                }
                        );
                    }
                }
            }
        }
    })
    .runs(100)
    .check();
}

fn request_context() -> request::Ctx {
    request::Ctx {
        auth: auth(),
        target_human: true,
        parent_released: true,
        has_capability: true,
        eligible: true,
        auto_release: false,
        receiving_owner: true,
        requester_owner: true,
        pending_child: false,
        proof_valid: true,
        batch_validated: true,
    }
}

// Traverse reachable kind/status pairs, including each outcome at the deadline.
// Compare legal successors before committing commands in the generated trace.
fn request_edge(s: request::State, e: request::Event, c: request::Ctx) -> Option<RequestState> {
    use RequestKind::{Approval, Ask, Handoff, Key, Takeover as Child};
    use RequestState::*;
    use request::Event as E;
    let live = matches!(s.state, Open | Pending | PendingRelease | Released);
    if live && s.deadline.is_some_and(|t| t <= c.auth.now) {
        return matches!(e, E::Sweep).then_some(if s.fallback { Fallback } else { Expired });
    }
    let recipient = c.auth.human && s.target == Some(c.auth.actor);
    let owner = c.requester_owner || s.requester == c.auth.actor;
    let claimant = s.claimant == Some(c.auth.actor);
    Some(match (s.kind, s.state, e) {
        (_, _, E::Stop) if live && owner => Withdrawn,
        (Key, Approved, E::Stop) if owner => Revoked,
        (Handoff, Delivered, E::Stop) if owner && s.form == Some(Form::Credential) => Revoked,
        (Ask, Pending | Fallback, E::Answer) if recipient => Answered,
        (Child, Pending, E::Approve | E::Reject) if recipient && c.parent_released => {
            if matches!(e, E::Approve) {
                Answered
            } else {
                Rejected
            }
        }
        (Approval, Pending, E::Approve | E::Reject) if recipient => {
            if matches!(e, E::Approve) {
                Approved
            } else {
                Rejected
            }
        }
        (Key, Pending, E::KeyGrant(yes)) if recipient && c.batch_validated => {
            if yes {
                Approved
            } else {
                Rejected
            }
        }
        (Handoff, Open, E::Claim) if c.eligible && s.target == Some(c.auth.actor) => {
            if c.auto_release {
                Released
            } else {
                PendingRelease
            }
        }
        (Handoff, PendingRelease, E::Approve | E::Reject) if c.receiving_owner && c.auth.human => {
            if matches!(e, E::Approve) {
                Released
            } else {
                Rejected
            }
        }
        (Handoff, Released, E::Progress) if claimant => Released,
        (Handoff, Released, E::Takeover) if claimant && !c.pending_child => Released,
        (Handoff, Released, E::Deliver(f))
            if claimant && c.proof_valid && !c.pending_child && s.form == Some(f) =>
        {
            Delivered
        }
        _ => return None,
    })
}

#[tear_pbt::test]
fn request_traces() {
    use RequestKind::{Approval, Ask, Handoff, Key, Takeover as Child};
    use request::{Effect, Event::*, step};
    property(traces(12), |_, ops| {
        for (kind, fallback, form) in [
            (Ask, true, None),
            (Ask, false, None),
            (Child, false, None),
            (Handoff, false, Some(Form::Text)),
            (Handoff, false, Some(Form::Credential)),
            (Approval, false, None),
            (Key, false, None),
        ] {
            let mut c = request_context();
            let end = c.auth.now + Duration::minutes(10);
            let open = Open {
                kind,
                target: Some(id(1)),
                deadline: (kind != Child).then_some(end),
                fallback,
                form,
            };
            let events = [
                open,
                Claim,
                Approve,
                Reject,
                Answer,
                Progress,
                Takeover,
                Deliver(Form::Text),
                Deliver(Form::Credential),
                KeyGrant(true),
                KeyGrant(false),
                Stop,
                Sweep,
            ];
            c.auth.actor = id(2);
            if kind == Child {
                assert!(
                    step(
                        None,
                        open,
                        request::Ctx {
                            parent_released: false,
                            ..c
                        }
                    )
                    .is_err()
                );
            }
            let mut s = step(None, open, c).unwrap().0;
            assert_eq!(
                s.state,
                if kind == Handoff {
                    RequestState::Open
                } else {
                    RequestState::Pending
                }
            );
            c.auth.actor = id(1);
            let mut seen = vec![s];
            let mut cursor = 0;
            while cursor < seen.len() {
                let prior = seen[cursor];
                cursor += 1;
                for now in boundary(end) {
                    let ctx = request::Ctx {
                        auth: Context { now, ..c.auth },
                        ..c
                    };
                    for event in events {
                        let result = step(Some(prior), event, ctx);
                        assert_eq!(
                            result.as_ref().ok().map(|(n, _)| n.state),
                            request_edge(prior, event, ctx),
                            "{prior:?} {event:?}"
                        );
                        if let Ok((next, _)) = result
                            && !seen.contains(&next)
                        {
                            seen.push(next)
                        }
                    }
                }
            }
            let mut claims = 0;
            for &(op, guard) in &ops {
                c.auth.now += Duration::minutes(1);
                c.auth.actor = if guard == 1 { id(3) } else { id(1) };
                c.auth.human = guard != 2;
                c.auto_release = guard % 2 == 0;
                c.parent_released = guard != 3;
                c.batch_validated = guard != 4;
                c.proof_valid = guard != 5;
                c.eligible = guard != 6;
                c.receiving_owner = guard != 7;
                c.requester_owner = guard != 8;
                let e = events[op as usize];
                let result = step(Some(s), e, c);
                assert_eq!(
                    result.as_ref().ok().map(|(n, _)| n.state),
                    request_edge(s, e, c)
                );
                if let Ok((next, effects)) = result {
                    if matches!(e, Claim) {
                        claims += 1;
                        assert_eq!(next.claimant, Some(c.auth.actor))
                    } else {
                        assert_eq!(next.claimant, s.claimant)
                    }
                    assert!(claims <= 1);
                    if matches!(e, Takeover) {
                        assert_eq!(effects, [Effect::OpenChild]);
                        c.pending_child = true;
                        assert!(step(Some(next), Deliver(form.unwrap()), c).is_err());
                    }
                    if matches!(next.state, RequestState::Expired | RequestState::Withdrawn)
                        && kind == Handoff
                    {
                        assert!(effects.contains(&Effect::CloseChildren));
                    }
                    if next.state == RequestState::Revoked {
                        assert_eq!(effects, [Effect::Invalidate])
                    }
                    s = next;
                }
            }
        }
    })
    .runs(100)
    .check();
}

#[tear_pbt::test]
fn handoff_child_blocks_delivery() {
    use request::{Event::*, step};
    property(
        (gens::bool(), gens::bool(), gens::bool()),
        |_, (credential, auto, approve)| {
            let form = if credential {
                Form::Credential
            } else {
                Form::Text
            };
            let mut c = request_context();
            c.auto_release = auto;
            let handoff = Open {
                kind: RequestKind::Handoff,
                target: Some(id(1)),
                deadline: Some(c.auth.now + Duration::hours(1)),
                fallback: false,
                form: Some(form),
            };
            let open = step(None, handoff, c).unwrap().0;
            let mut parent = step(Some(open), Claim, c).unwrap().0;
            if !auto {
                parent = step(Some(parent), Approve, c).unwrap().0
            }
            assert_eq!(parent.state, RequestState::Released);
            assert!(step(Some(parent), Claim, c).is_err());
            let child = Open {
                kind: RequestKind::Takeover,
                target: Some(id(1)),
                deadline: None,
                fallback: false,
                form: None,
            };
            let (parent, _) = step(Some(parent), Takeover, c).unwrap();
            let pending = step(None, child, c).unwrap().0;
            c.pending_child = true;
            for e in [Takeover, Deliver(form)] {
                assert!(step(Some(parent), e, c).is_err())
            }
            let decision = if approve { Approve } else { Reject };
            assert!(
                step(
                    Some(pending),
                    decision,
                    request::Ctx {
                        parent_released: false,
                        ..c
                    }
                )
                .is_err()
            );
            let closed = step(Some(pending), decision, c).unwrap().0;
            c.pending_child = closed.state == RequestState::Pending;
            assert_eq!(
                step(Some(parent), Deliver(form), c).unwrap().0.state,
                RequestState::Delivered
            );
        },
    )
    .runs(100)
    .check();
}

fn target(n: u128) -> Target {
    Target {
        actor: id(1),
        connection: id(n),
    }
}
fn vault_context() -> vault::Ctx {
    vault::Ctx {
        auth: auth(),
        connection: id(1),
        approver: true,
        eligible: true,
        versions_current: true,
        root_valid: true,
        connected: true,
        target_already_active: false,
    }
}

// Regression: tear shrank +549 ms to exactly 0 ms. With actor 1 on connection 2,
// redeeming connection 1's active root at 00:15:00Z returned Expired.
#[tear_pbt::test]
fn wrong_connection_cannot_probe_lease_status() {
    use vault::{Event::Redeem, State::Lease, step};
    property(gens::i32_range(-1000..=1000), |_, delta| {
        let mut c = vault_context();
        let expires_at = c.auth.now + Duration::minutes(15);
        c.auth.now = expires_at + Duration::milliseconds(delta.into());
        c.connection = id(2);
        for state in [LeaseState::Active, LeaseState::Expired, LeaseState::Revoked] {
            for root in [true, false] {
                let lease = Lease {
                    state,
                    root,
                    target: target(1),
                    expires_at,
                };
                assert_eq!(
                    step(Some(lease), Redeem, c),
                    Err(ErrorCode::TargetMismatch),
                    "{lease:?}, delta={delta}"
                );
            }
        }
    })
    .runs(100)
    .check();
}

fn duration(m: Minutes) -> Duration {
    Duration::minutes(u16::from(m).into())
}

#[tear_pbt::test]
fn batch_traces() {
    use BatchState::*;
    use vault::{Effect, Event::*, State::Batch, step};
    property((gens::u8_range(0..=2), traces(8)), |_, (index, ops)| {
        let minutes = [Minutes::Fifteen, Minutes::Thirty, Minutes::Sixty][index as usize];
        let other = target(2);
        let target = target(1);
        let mut c = vault_context();
        let request = Request { target, minutes };
        let approve = Approve { target, minutes };
        let events = [
            request,
            approve,
            Reject,
            Sweep,
            Revoke,
            Grant(other),
            Extend(target, minutes),
            Redeem,
            Invalidate,
        ];
        let deadline = c.auth.now + Duration::days(1);
        let (mut batch, effects) = step(None, request, c).unwrap();
        assert_eq!(
            batch,
            Batch {
                state: Pending,
                target,
                minutes,
                deadline
            }
        );
        assert_eq!(effects, [Effect::OpenCard]);
        for now in boundary(deadline) {
            let ctx = vault::Ctx {
                auth: Context { now, ..c.auth },
                ..c
            };
            for state in [Pending, Approved, Rejected, Expired, Revoked] {
                for event in events {
                    let allowed = state == Pending
                        && if now < deadline {
                            matches!(event, Approve { .. } | Reject | Revoke)
                        } else {
                            matches!(event, Sweep)
                        };
                    assert_eq!(
                        step(
                            Some(Batch {
                                state,
                                target,
                                minutes,
                                deadline
                            }),
                            event,
                            ctx
                        )
                        .is_ok(),
                        allowed
                    );
                }
            }
        }
        for root in [true, false] {
            for state in [LeaseState::Active, LeaseState::Expired, LeaseState::Revoked] {
                let lease = vault::State::Lease {
                    state,
                    target,
                    root,
                    expires_at: deadline,
                };
                for now in boundary(deadline) {
                    let ctx = vault::Ctx {
                        auth: Context { now, ..c.auth },
                        ..c
                    };
                    for event in events {
                        let allowed = state == LeaseState::Active
                            && if now >= deadline {
                                matches!(event, Sweep)
                            } else {
                                matches!(event, Revoke | Redeem)
                                    || (root && matches!(event, Grant(_) | Extend(..)))
                            };
                        assert_eq!(
                            step(Some(lease), event, ctx).is_ok(),
                            allowed,
                            "{lease:?} {event:?}"
                        );
                    }
                }
            }
        }
        let mut roots = 0;
        for (op, guard) in ops {
            c.auth.now += Duration::hours(3);
            c.approver = guard != 1;
            c.auth.human = guard != 2;
            c.versions_current = guard != 3;
            c.eligible = guard != 4;
            let event = events[op as usize];
            let result = step(Some(batch), event, c);
            let due = c.auth.now >= deadline;
            let review = c.auth.human && c.approver;
            let valid = matches!(batch, Batch { state: Pending, .. })
                && match event {
                    Approve { .. } => !due && review && c.versions_current && c.eligible,
                    Reject => !due && review,
                    Revoke => !due,
                    Sweep => due,
                    _ => false,
                };
            assert_eq!(result.is_ok(), valid);
            if let Ok((next, effects)) = result {
                let mut expected = vec![Effect::CloseCard];
                let state = match event {
                    Approve { .. } => {
                        roots += 1;
                        expected.push(Effect::Root(vault::State::Lease {
                            state: LeaseState::Active,
                            target,
                            root: true,
                            expires_at: c.auth.now + duration(minutes),
                        }));
                        Approved
                    }
                    Reject => Rejected,
                    Revoke => Revoked,
                    Sweep => Expired,
                    _ => unreachable!(),
                };
                assert_eq!(effects, expected);
                assert_eq!(
                    next,
                    Batch {
                        state,
                        target,
                        minutes,
                        deadline
                    }
                );
                assert!(roots <= 1);
                batch = next;
            }
        }
    })
    .runs(100)
    .check();
}

#[tear_pbt::test]
fn lease_tree_traces() {
    use LeaseState::*;
    use vault::{Effect, Event::*, State::Lease, step};
    property(traces(8), |_, ops| {
        let mut c = vault_context();
        let minutes = Minutes::Fifteen;
        let t = target(1);
        let batch = step(None, Request { target: t, minutes }, c).unwrap().0;
        let (_, effects) = step(Some(batch), Approve { target: t, minutes }, c).unwrap();
        let Effect::Root(root) = effects[1] else {
            panic!()
        };
        let mut tree = vec![root];
        for i in 2..=4 {
            let (_, effects) = step(Some(root), Grant(target(i)), c).unwrap();
            let Effect::Child(child) = effects[0] else {
                panic!()
            };
            assert_eq!(
                child,
                Lease {
                    state: Active,
                    target: target(i),
                    root: false,
                    expires_at: c.auth.now + duration(minutes)
                }
            );
            tree.push(child);
        }
        // Check the whole tree even when the generated trace stops before revocation.
        for event in [Revoke, Invalidate, Sweep] {
            let mut ctx = c;
            ctx.versions_current = !matches!(event, Invalidate);
            if matches!(event, Sweep) {
                ctx.auth.now += duration(minutes)
            }
            let (ended, effects) = step(Some(root), event, ctx).unwrap();
            assert_eq!(effects, [Effect::EndChildren, Effect::EndBatch]);
            assert!(step(Some(ended), Redeem, ctx).is_err());
            for &child in &tree[1..] {
                let Lease { target, .. } = child else {
                    panic!()
                };
                ctx.connection = target.connection;
                ctx.root_valid = false;
                assert!(step(Some(child), Redeem, ctx).is_err());
            }
        }
        for (op, guard) in ops {
            let index = usize::from(guard) % tree.len();
            let prior = tree[index];
            let Lease {
                state,
                target: bound,
                root,
                expires_at,
            } = prior
            else {
                panic!()
            };
            let Lease {
                state: root_state,
                expires_at: limit,
                ..
            } = tree[0]
            else {
                panic!()
            };
            c.auth.now += Duration::minutes(1);
            c.connection = bound.connection;
            c.root_valid = root_state == Active && c.auth.now < limit;
            let event = [
                Extend(bound, minutes),
                Redeem,
                Revoke,
                Sweep,
                Invalidate,
                Grant(target(10 + tree.len() as u128)),
                Request { target: t, minutes },
                Approve { target: t, minutes },
                Reject,
            ][op as usize];
            c.versions_current = !matches!(event, Invalidate);
            let result = step(Some(prior), event, c);
            let due = c.auth.now >= expires_at;
            let allowed = state == Active
                && if due {
                    matches!(event, Sweep)
                } else {
                    match event {
                        Extend(..) | Grant(_) => root && c.root_valid,
                        Redeem => c.root_valid,
                        Revoke | Invalidate => true,
                        _ => false,
                    }
                };
            assert_eq!(result.is_ok(), allowed);
            if let Ok((next, effects)) = result {
                let mut expected = vec![];
                let mut end = expires_at;
                let status = match event {
                    Extend(..) => {
                        end += duration(minutes);
                        Active
                    }
                    Grant(dest) => {
                        let child = Lease {
                            state: Active,
                            target: dest,
                            root: false,
                            expires_at: end,
                        };
                        tree.push(child);
                        expected.push(Effect::Child(child));
                        Active
                    }
                    Redeem => {
                        expected.push(Effect::StampUseAndRelease);
                        Active
                    }
                    Revoke | Invalidate => Revoked,
                    Sweep => Expired,
                    _ => unreachable!(),
                };
                if root && status != Active {
                    expected.extend([Effect::EndChildren, Effect::EndBatch])
                }
                assert_eq!(effects, expected);
                assert_eq!(
                    next,
                    Lease {
                        state: status,
                        target: bound,
                        root,
                        expires_at: end
                    }
                );
                tree[index] = next;
            }
            let Lease {
                expires_at: limit,
                state: root_state,
                ..
            } = tree[0]
            else {
                panic!()
            };
            for &lease in &tree {
                let Lease {
                    expires_at,
                    target,
                    state,
                    ..
                } = lease
                else {
                    panic!()
                };
                assert!(expires_at <= limit);
                let mut ctx = vault_context();
                ctx.connection = target.connection;
                for now in boundary(expires_at) {
                    ctx.auth.now = now;
                    ctx.root_valid = root_state == Active && now < limit;
                    assert_eq!(
                        step(Some(lease), Redeem, ctx).is_ok(),
                        state == Active && ctx.root_valid && now < expires_at
                    );
                    assert!(
                        step(
                            Some(lease),
                            Redeem,
                            vault::Ctx {
                                versions_current: false,
                                ..ctx
                            }
                        )
                        .is_err()
                    );
                    assert!(
                        step(
                            Some(lease),
                            Redeem,
                            vault::Ctx {
                                connected: false,
                                ..ctx
                            }
                        )
                        .is_err()
                    );
                }
            }
        }
    })
    .runs(100)
    .check();
}

fn oauth_context() -> oauth::Ctx {
    oauth::Ctx {
        now: auth().now,
        human_authorized: true,
        client_bound: true,
        pkce_valid: true,
        proof_valid: true,
        token_verified: true,
        disabled: false,
    }
}

#[tear_pbt::test]
fn device_traces() {
    use oauth::{Effect, Event::*, State::*, step};
    property(traces(7), |_, ops| {
        let mut c = oauth_context();
        let events = [
            Begin,
            Confirm,
            Deny,
            Consume,
            Refresh(0),
            Sweep,
            Logout,
            Disable,
        ];
        let mut state = None;
        let mut families = 0;
        for (op, guard) in ops {
            c.now += Duration::minutes(1);
            c.human_authorized = guard != 1;
            c.client_bound = guard != 2;
            c.pkce_valid = guard != 3;
            c.proof_valid = guard != 4;
            c.disabled = guard == 5;
            let event = if state.is_none() {
                Begin
            } else {
                events[op as usize]
            };
            let result = step(state, event, c);
            let bound = c.client_bound && c.pkce_valid && c.proof_valid;
            let legal = match (state, event) {
                (None, Begin) => bound,
                (Some(Pending { deadline }), Confirm | Deny) => {
                    c.human_authorized && c.now < deadline
                }
                (Some(Pending { deadline } | Authorized { deadline }), Sweep) => c.now >= deadline,
                (Some(Authorized { deadline }), Consume) => {
                    bound && !c.disabled && c.now < deadline
                }
                (Some(Active { .. }), _) => break,
                _ => false,
            };
            assert_eq!(result.is_ok(), legal);
            if let Ok((next, effects)) = result {
                if matches!(event, Consume) {
                    families += 1;
                    assert_eq!(effects, [Effect::IssueFamily]);
                    assert_eq!(
                        next,
                        Active {
                            generation: 0,
                            grace_until: None,
                            deadline: c.now + Duration::days(30)
                        }
                    );
                    assert!(step(Some(next), Consume, c).is_err());
                } else {
                    assert!(effects.is_empty())
                }
                assert!(families <= 1);
                state = Some(next);
            }
        }
        let mut c = oauth_context();
        let deadline = c.now + Duration::minutes(10);
        let pending = step(None, Begin, c).unwrap().0;
        assert_eq!(pending, Pending { deadline });
        let authorized = step(Some(pending), Confirm, c).unwrap().0;
        assert_eq!(authorized, Authorized { deadline });
        for now in boundary(deadline) {
            c.now = now;
            for state in [pending, authorized, Denied, Revoked, Expired] {
                for event in events {
                    let allowed = match (state, event) {
                        (Pending { .. }, Confirm | Deny) | (Authorized { .. }, Consume) => {
                            now < deadline
                        }
                        (Pending { .. } | Authorized { .. }, Sweep) => now >= deadline,
                        _ => false,
                    };
                    assert_eq!(step(Some(state), event, c).is_ok(), allowed);
                }
            }
        }
    })
    .runs(100)
    .check();
}

#[tear_pbt::test]
fn refresh_traces() {
    use oauth::{Effect::*, Event::*, State::*, step};
    property(traces(8), |_, ops| {
        let mut c = oauth_context();
        let pending = step(None, Begin, c).unwrap().0;
        let authorized = step(Some(pending), Confirm, c).unwrap().0;
        let mut active = step(Some(authorized), Consume, c).unwrap().0;
        let deadline = c.now + Duration::days(30);
        let end = || vec![EraseReplay, InvalidateConnection];
        let grace = Duration::seconds(30);
        // Force two rotations so that every trace has both a previous and a spent token.
        for g in 0..2 {
            let next = Active {
                generation: g + 1,
                grace_until: Some(c.now + grace),
                deadline,
            };
            assert_eq!(step(Some(active), Refresh(g), c), Ok((next, vec![Rotate])));
            active = next;
            for now in boundary(c.now + grace) {
                let ctx = oauth::Ctx { now, ..c };
                for token in 0..=g + 1 {
                    let event = Refresh(token);
                    assert_eq!(
                        step(
                            Some(active),
                            event,
                            oauth::Ctx {
                                proof_valid: false,
                                ..ctx
                            }
                        ),
                        Err(ErrorCode::Unauthenticated)
                    );
                    let result = step(Some(active), event, ctx);
                    if token < g || (token == g && now >= c.now + grace) {
                        assert_eq!(result, Ok((Revoked, end())));
                    } else if now < c.now + grace {
                        assert_eq!(result, Ok((active, vec![ReplaySuccessor])));
                    } else {
                        assert_eq!(
                            result,
                            Ok((
                                Active {
                                    generation: g + 2,
                                    grace_until: Some(now + grace),
                                    deadline
                                },
                                vec![Rotate]
                            ))
                        );
                    }
                }
            }
            if g == 0 {
                c.now += grace
            }
        }
        for event in [Begin, Confirm, Deny, Consume, Sweep, Disable] {
            assert_eq!(
                step(Some(active), event, c),
                Err(ErrorCode::InvalidTransition)
            );
        }
        for now in boundary(deadline) {
            let ctx = oauth::Ctx { now, ..c };
            for event in [Sweep, Refresh(2)] {
                let result = step(Some(active), event, ctx);
                if now >= deadline {
                    assert_eq!(result, Ok((Expired, end())))
                } else {
                    assert!(matches!(result, Ok((Active { .. }, _))))
                }
            }
        }
        for (op, guard) in ops {
            c.now += Duration::milliseconds([0, 1, 29_999, 30_000, 30_001][guard as usize % 5]);
            let Active {
                generation: g,
                grace_until,
                ..
            } = active
            else {
                for event in [
                    Begin,
                    Confirm,
                    Deny,
                    Consume,
                    Refresh(0),
                    Logout,
                    Disable,
                    Sweep,
                ] {
                    assert!(step(Some(active), event, c).is_err())
                }
                break;
            };
            let event = [
                Refresh(g),
                Refresh(g - 1),
                Refresh(g - 2),
                Refresh(g + 1),
                Sweep,
                Logout,
                Disable,
                Refresh(g),
                Refresh(g),
            ][op as usize];
            c.disabled = matches!(event, Disable);
            c.proof_valid = guard != 1;
            c.client_bound = guard != 2;
            c.token_verified = guard != 3;
            let replay = grace_until.is_some_and(|t| t > c.now);
            let result = step(Some(active), event, c);
            let expected = match event {
                Refresh(_) | Logout if !c.proof_valid || !c.client_bound || !c.token_verified => {
                    Err(ErrorCode::Unauthenticated)
                }
                Refresh(token) if token > g => Err(ErrorCode::Unauthenticated),
                Refresh(token) if replay && token >= g - 1 => Ok((active, vec![ReplaySuccessor])),
                Refresh(token) if token == g => Ok((
                    Active {
                        generation: g + 1,
                        grace_until: Some(c.now + grace),
                        deadline,
                    },
                    vec![Rotate],
                )),
                Refresh(_) | Disable | Logout => Ok((Revoked, end())),
                Sweep if grace_until.is_some() && !replay => Ok((
                    Active {
                        generation: g,
                        grace_until: None,
                        deadline,
                    },
                    vec![EraseReplay],
                )),
                _ => Err(ErrorCode::InvalidTransition),
            };
            assert_eq!(result, expected);
            if let Ok((next, _)) = result {
                active = next
            }
        }
    })
    .runs(100)
    .check();
}

#[tear_pbt::test]
fn wire_refs_and_counters() {
    property(
        (
            gens::u32_range(1..=u32::MAX),
            gens::i64_range(0..=i64::MAX),
            gens::alphanumeric().max_len(64),
        ),
        |_, (n, count, slug)| {
            let slug = format!("docs/{}-{n}", slug.to_ascii_lowercase());
            for (text, expected) in [
                (format!("Z-{n}"), Ref::Issue(n)),
                (format!("ZCK-{n}"), Ref::Issue(n)),
                (format!("wiki:{slug}"), Ref::Wiki(slug)),
                (
                    format!("request:{}", id(n.into())),
                    Ref::Object {
                        kind: "request".into(),
                        id: id(n.into()),
                    },
                ),
            ] {
                let parsed: Ref = serde_json::from_value(serde_json::json!(text)).unwrap();
                assert_eq!(parsed, expected);
                assert_eq!(serde_json::to_value(&parsed).unwrap(), expected.to_string());
                assert_eq!(parsed.to_string().parse::<Ref>().unwrap(), parsed);
            }
            for value in [count, 0, i64::MAX] {
                let s = format!("\"{value}\"");
                let seq = Seq::new(value).unwrap();
                let rev = Rev::new(value).unwrap();
                assert_eq!(serde_json::to_string(&seq).unwrap(), s);
                assert_eq!(serde_json::to_string(&rev).unwrap(), s);
                assert_eq!(serde_json::from_str::<Seq>(&s).unwrap(), seq);
                assert_eq!(serde_json::from_str::<Rev>(&s).unwrap(), rev);
                for invalid in [
                    format!("\"0{value}\""),
                    value.to_string(),
                    format!("\"-{value}\""),
                ] {
                    assert!(serde_json::from_str::<Seq>(&invalid).is_err());
                    assert!(serde_json::from_str::<Rev>(&invalid).is_err());
                }
            }
        },
    )
    .runs(100)
    .check();
}

#[tear_pbt::test]
fn key_names_and_secret_redaction() {
    property(
        (
            gens::alphanumeric().max_len(64),
            gens::string_of(gens::char(), 0..=128),
        ),
        |_, (part, text)| {
            let collection = format!("test-{}", part.to_ascii_lowercase());
            let name = format!("_{}", part.to_ascii_uppercase());
            let path = format!("{collection}/{name}");
            let parsed = path.parse::<KeyName>().unwrap();
            assert_eq!(parsed.parts(), (collection.as_str(), name.as_str()));
            assert_eq!(
                serde_json::from_value::<KeyName>(serde_json::json!(path)).unwrap(),
                parsed
            );
            for bad in [
                format!("-{path}"),
                format!("A{path}"),
                format!("{path}/"),
                format!("{path}a"),
                format!("{collection}/9{name}"),
            ] {
                assert!(bad.parse::<KeyName>().is_err());
            }
            for value in [text.clone(), format!("CANARY-🗝-{text}")] {
                if value.contains('\0') {
                    assert_eq!(Secret::new(value).unwrap_err(), ErrorCode::InvalidInput);
                    continue;
                }
                let secret = Secret::new(value).unwrap();
                assert_eq!(format!("{secret:?}"), "[REDACTED]");
                assert_eq!(format!("{secret:#?}"), "[REDACTED]");
            }
        },
    )
    .runs(100)
    .check();
}
