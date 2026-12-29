use chrono::Duration;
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
fn boundary(deadline: Time) -> [(Time, bool); 3] {
    let ms = Duration::milliseconds(1);
    [
        (deadline - ms, false),
        (deadline, true),
        (deadline + ms, true),
    ]
}
fn editor() -> issue::Ctx {
    issue::Ctx {
        auth: auth(),
        owner: id(1),
        review_required: false,
        blocked: false,
        proof: None,
    }
}

#[test]
fn issue_status_matrix() {
    use Status::*;
    use issue::{Effect, Event::*, State, step};
    let (created, effects) = step(None, Create, editor()).unwrap();
    assert_eq!(created.status, Triage);
    assert_eq!(effects, [Effect::AllocateNumber]);
    let all = [Triage, Backlog, Todo, InProgress, InReview, Done, Canceled];
    for a in all {
        let state = Some(State {
            status: a,
            expires_at: (a == Backlog).then_some(auth().now),
        });
        let open = !matches!(a, Done | Canceled);
        for b in all {
            let result = step(state, Move(b), editor());
            assert_eq!(
                result.is_ok(),
                open && a != b && !matches!(b, Done | Canceled)
            );
            if let Ok((s, _)) = result {
                assert_eq!(s.expires_at.is_some(), b == Backlog)
            }
        }
        for (e, ok) in [
            (Create, false),
            (Reopen, !open),
            (Cancel, open),
            (Finish, open),
            (RenewBacklog, a == Backlog),
            (Sweep, a == Backlog),
        ] {
            assert_eq!(step(state, e, editor()).is_ok(), ok);
        }
    }
}
#[test]
fn evidence_review_blockers_and_stale_edits() {
    use Status::*;
    use issue::{Event::*, step};
    let mut c = editor();
    let s = Some(step(None, Create, c).unwrap().0);
    c.blocked = true;
    assert_eq!(
        step(s, Move(InProgress), c),
        Err(ErrorCode::InvalidTransition)
    );
    c.auth.human = false;
    assert_eq!(step(s, Finish, c), Err(ErrorCode::InvalidInput));
    c.proof = Some(false);
    assert!(step(s, Finish, c).is_err());
    c.proof = Some(true);
    assert_eq!(step(s, Finish, c).unwrap().0.status, Done);
    c.review_required = true;
    let review = Some(step(s, Move(InReview), c).unwrap().0);
    assert!(step(review, Finish, c).is_err());
    c.auth.human = true;
    assert!(step(s, Finish, c).is_err());
    assert!(step(review, Finish, c).is_ok());
    c.auth.expected = Rev::ZERO;
    assert_eq!(step(review, Finish, c), Err(ErrorCode::StaleRevision));
    c.auth.authorized = false;
    assert_eq!(step(review, Cancel, c), Err(ErrorCode::Forbidden));
}
#[test]
fn backlog_sweep_and_owner_renewal() {
    use issue::{Effect, Event::*, step};
    let mut c = editor();
    let start = step(None, Create, c).unwrap().0;
    let s = step(Some(start), Move(Status::Backlog), c).unwrap().0;
    let end = c.auth.now + Duration::hours(168);
    assert_eq!(s.expires_at, Some(end));
    for (now, due) in boundary(end) {
        c.auth.now = now;
        let result = step(Some(s), Sweep, c);
        assert_eq!(result.is_ok(), due);
        if due {
            assert_eq!(result.unwrap().1, [Effect::NotifyOwnerWithUndo]);
        }
    }
    c.auth.now = end - Duration::hours(1);
    assert_eq!(
        step(Some(s), RenewBacklog, c).unwrap().0.expires_at,
        Some(c.auth.now + Duration::hours(168))
    );
    c.auth.actor = id(2);
    assert_eq!(step(Some(s), RenewBacklog, c), Err(ErrorCode::Forbidden));
}
#[test]
fn directed_cycles_and_sorted_relations() {
    let edges = [
        (id(1), id(2)),
        (id(2), id(3)),
        (id(3), id(4)),
        (id(2), id(5)),
    ];
    assert!(issue::check_cycle(id(4), id(1), edges).is_err());
    assert!(issue::check_cycle(id(4), id(5), edges).is_ok());
    assert!(issue::check_cycle(id(1), id(1), []).is_err());
    assert_eq!(issue::relates(id(2), id(1)).unwrap(), (id(1), id(2)));
}
#[test]
fn proposal_freeze_approval_and_terminal_states() {
    use ProposalState::*;
    use proposal::{Effect, Event::*, step};
    for kind in [ProposalKind::Draft, ProposalKind::Suggestion] {
        let mut c = proposal::Ctx {
            auth: auth(),
            target_rev: Rev::ZERO,
            evidence: None,
            author_is_agent: true,
        };
        let submit = Submit {
            kind,
            reviewer: id(1),
        };
        assert_eq!(step(None, submit, c), Err(ErrorCode::InvalidInput));
        c.evidence = Some(true);
        let s = step(None, submit, c).unwrap().0;
        assert_eq!(s.expires_at, c.auth.now + Duration::hours(168));
        let (accepted, effects) = step(Some(s), Approve, c).unwrap();
        assert_eq!(accepted.state, Accepted);
        assert_eq!(
            effects[1],
            if kind == ProposalKind::Draft {
                Effect::CreateIssue
            } else {
                Effect::ApplyFrozen
            }
        );
        assert_eq!(step(Some(s), Reject, c).unwrap().0.state, Rejected);
        for terminal in [Accepted, Rejected, Expired] {
            for e in [submit, Approve, Reject, Sweep] {
                assert!(
                    step(
                        Some(proposal::State {
                            state: terminal,
                            ..s
                        }),
                        e,
                        c
                    )
                    .is_err()
                )
            }
        }
        c.target_rev = 1.into();
        assert_eq!(step(Some(s), Approve, c), Err(ErrorCode::StaleRevision));
        c.target_rev = Rev::ZERO;
        c.auth.human = false;
        assert_eq!(step(Some(s), Approve, c), Err(ErrorCode::Forbidden));
        c.auth = auth();
        c.auth.actor = id(2);
        assert_eq!(step(Some(s), Reject, c), Err(ErrorCode::Forbidden));
    }
}
#[test]
fn proposal_sweep_boundary() {
    use proposal::{Event::*, step};
    let mut c = proposal::Ctx {
        auth: auth(),
        target_rev: 2.into(),
        evidence: Some(true),
        author_is_agent: false,
    };
    let s = step(
        None,
        Submit {
            kind: ProposalKind::Suggestion,
            reviewer: id(1),
        },
        c,
    )
    .unwrap()
    .0;
    for (now, due) in boundary(s.expires_at) {
        c.auth.now = now;
        assert_eq!(step(Some(s), Sweep, c).is_ok(), due);
        assert_eq!(step(Some(s), Approve, c).is_ok(), !due);
    }
}

fn participant() -> request::Ctx {
    request::Ctx {
        auth: auth(),
        target_human: true,
        has_capability: false,
        eligible: true,
        auto_release: false,
        receiving_owner: true,
        requester_owner: false,
        proof_valid: true,
        batch_validated: true,
    }
}
fn open(kind: RequestKind) -> request::Event {
    request::Event::Open {
        kind,
        target: Some(id(2)),
        deadline: Some(auth().now + Duration::days(1)),
        fallback: false,
        form: (kind == RequestKind::Handoff).then_some(Form::Text),
    }
}
#[test]
fn ask_fallback_and_deadlines() {
    use request::{Event::*, step};
    let mut c = participant();
    let mut s = step(None, open(RequestKind::Ask), c).unwrap().0;
    assert_eq!(step(Some(s), Answer, c), Err(ErrorCode::Forbidden));
    c.auth.actor = id(2);
    for (now, due) in boundary(s.deadline.unwrap()) {
        c.auth.now = now;
        assert_eq!(step(Some(s), Answer, c).is_ok(), !due);
        assert_eq!(step(Some(s), Sweep, c).is_ok(), due);
        if due {
            assert_eq!(
                step(Some(s), Sweep, c).unwrap().0.state,
                RequestState::Expired
            )
        }
    }
    s.fallback = true;
    let fallback = step(Some(s), Sweep, c).unwrap().0;
    assert_eq!(fallback.state, RequestState::Fallback);
    assert_eq!(
        step(Some(fallback), Answer, c).unwrap().0.state,
        RequestState::Answered
    );
    assert!(step(Some(fallback), Sweep, c).is_err());
}
/// What only tells somebody something is put away by whom it tells. Nothing else is.
#[test]
fn only_a_notice_is_ended_by_its_target() {
    use request::{Event::*, step};
    for kind in [
        RequestKind::Ask,
        RequestKind::Approval,
        RequestKind::Key,
        RequestKind::Handoff,
    ] {
        for tells in [false, true] {
            let mut c = participant();
            let mut s = step(None, open(kind), c).unwrap().0;
            s.tells = tells;
            c.requester_owner = false;
            for (who, human) in [(id(2), true), (id(2), false), (id(3), true)] {
                (c.auth.actor, c.auth.human) = (who, human);
                let may = kind == RequestKind::Ask && tells && who == id(2) && human;
                let stopped = step(Some(s), Stop, c);
                assert_eq!(stopped.is_ok(), may, "{kind:?} {tells} {who} {human}");
                if !may {
                    assert_eq!(stopped, Err(ErrorCode::Forbidden));
                }
            }
        }
    }
}
#[test]
fn human_decisions_and_key_approval_are_distinct() {
    use RequestState::{Approved, Rejected, Revoked};
    use request::{Event::*, step};
    for kind in [RequestKind::Approval, RequestKind::Key] {
        let mut c = participant();
        let pending = Some(step(None, open(kind), c).unwrap().0);
        assert_eq!(
            step(pending, Stop, c).unwrap().0.state,
            RequestState::Withdrawn
        );
        c.auth.actor = id(2);
        let key = kind == RequestKind::Key;
        let grant = if key { KeyGrant(true) } else { Approve };
        let reject = if key { KeyGrant(false) } else { Reject };
        c.auth.human = false;
        assert_eq!(step(pending, grant, c), Err(ErrorCode::Forbidden));
        c.auth.human = true;
        assert_eq!(step(pending, reject, c).unwrap().0.state, Rejected);
        let (s, effects) = step(pending, grant, c).unwrap();
        assert_eq!(s.state, Approved);
        assert_eq!(
            effects.contains(&request::Effect::Apply),
            kind == RequestKind::Approval
        );
        assert!(step(Some(s), grant, c).is_err());
        if key {
            assert!(step(pending, Approve, c).is_err());
            assert_eq!(step(Some(s), Stop, participant()).unwrap().0.state, Revoked);
            c.batch_validated = false;
            assert!(step(pending, grant, c).is_err());
        }
    }
}
#[test]
fn nobody_opens_a_takeover_any_more() {
    let opened = request::step(None, open(RequestKind::Takeover), participant());
    assert_eq!(opened, Err(ErrorCode::InvalidInput));
}
#[test]
fn handoff_claim_release_proof_and_credential_revocation() {
    use RequestState::{Delivered, PendingRelease, Released, Revoked};
    use request::{Event::*, step};
    for form in [Form::Text, Form::Credential] {
        let mut c = participant();
        let mut s = step(None, open(RequestKind::Handoff), c).unwrap().0;
        s.form = Some(form);
        assert_eq!(step(Some(s), Claim, c), Err(ErrorCode::Forbidden));
        c.auth.actor = id(2);
        c.auth.expected = 2.into();
        assert_eq!(step(Some(s), Claim, c), Err(ErrorCode::StaleRevision));
        c.auth.expected = 1.into();
        let pending = step(Some(s), Claim, c).unwrap().0;
        assert_eq!(pending.state, PendingRelease);
        assert!(step(Some(pending), Claim, c).is_err());
        assert_eq!(
            step(Some(pending), Reject, c).unwrap().0.state,
            RequestState::Rejected
        );
        c.receiving_owner = false;
        assert!(step(Some(pending), Approve, c).is_err());
        let released = step(Some(pending), Approve, participant()).unwrap().0;
        c.auto_release = true;
        assert_eq!(step(Some(s), Claim, c).unwrap().0, released);
        assert_eq!(released.state, Released);
        assert_eq!(step(Some(released), Progress, c).unwrap().0, released);
        c.proof_valid = false;
        assert!(step(Some(released), Deliver(form), c).is_err());
        c.proof_valid = true;
        assert!(step(Some(released), Deliver(form), participant()).is_err());
        let delivered = step(Some(released), Deliver(form), c).unwrap().0;
        assert_eq!(delivered.state, Delivered);
        let stop = step(Some(delivered), Stop, participant());
        assert_eq!(stop.is_ok(), form == Form::Credential);
        if let Ok((state, _)) = stop {
            assert_eq!(state.state, Revoked)
        }
    }
}
#[test]
fn handoff_approval_key_timeout_and_withdraw() {
    use request::{Effect, Event::*, step};
    for kind in [
        RequestKind::Handoff,
        RequestKind::Approval,
        RequestKind::Key,
    ] {
        let mut c = participant();
        let s = step(None, open(kind), c).unwrap().0;
        let (stopped, effects) = step(Some(s), Stop, c).unwrap();
        assert_eq!(stopped.state, RequestState::Withdrawn);
        assert!(effects.contains(&Effect::CloseChildren));
        c.auth.actor = id(3);
        assert_eq!(step(Some(s), Stop, c), Err(ErrorCode::Forbidden));
        for (now, due) in boundary(s.deadline.unwrap()) {
            c.auth.now = now;
            assert_eq!(step(Some(s), Sweep, c).is_ok(), due);
        }
    }
}

fn holder() -> vault::Ctx {
    vault::Ctx {
        auth: auth(),
        connection: id(3),
        approver: true,
        eligible: true,
        versions_current: true,
        root_valid: true,
        connected: true,
        target_already_active: false,
    }
}
fn target() -> Target {
    Target {
        actor: id(1),
        connection: id(3),
    }
}
fn pending_batch() -> vault::State {
    vault::step(
        None,
        vault::Event::Request {
            target: target(),
            minutes: Minutes::Fifteen,
        },
        holder(),
    )
    .unwrap()
    .0
}
fn root() -> vault::State {
    let (_, effects) = vault::step(
        Some(pending_batch()),
        vault::Event::Approve {
            target: target(),
            minutes: Minutes::Fifteen,
        },
        holder(),
    )
    .unwrap();
    let vault::Effect::Root(s) = effects[1] else {
        panic!()
    };
    s
}
#[test]
fn batch_approval_is_bound_and_expires() {
    use vault::{Effect, Event::*, State, step};
    let s = pending_batch();
    let State::Batch { deadline, .. } = s else {
        panic!()
    };
    assert_eq!(deadline, auth().now + Duration::hours(24));
    let mut c = holder();
    let approve = Approve {
        target: target(),
        minutes: Minutes::Fifteen,
    };
    assert_eq!(
        step(
            Some(s),
            Approve {
                target: target(),
                minutes: Minutes::Sixty
            },
            c
        ),
        Err(ErrorCode::InvalidInput)
    );
    assert_eq!(
        step(
            Some(s),
            Approve {
                target: Target {
                    connection: id(4),
                    ..target()
                },
                minutes: Minutes::Fifteen
            },
            c
        ),
        Err(ErrorCode::TargetMismatch)
    );
    c.auth.human = false;
    assert_eq!(step(Some(s), approve, c), Err(ErrorCode::Forbidden));
    c.auth = auth();
    c.versions_current = false;
    assert_eq!(step(Some(s), approve, c), Err(ErrorCode::KeyChanged));
    c.versions_current = true;
    for (e, expected) in [
        (Reject, BatchState::Rejected),
        (Revoke, BatchState::Revoked),
    ] {
        let (closed, effects) = step(Some(s), e, c).unwrap();
        assert!(matches!(closed,State::Batch{state,..} if state==expected));
        assert_eq!(effects, [Effect::CloseCard]);
        assert!(step(Some(closed), approve, c).is_err());
    }
    for (now, due) in boundary(deadline) {
        c.auth.now = now;
        assert_eq!(step(Some(s), approve, c).is_ok(), !due);
        assert_eq!(step(Some(s), Sweep, c).is_ok(), due);
    }
}
#[test]
fn exact_lease_principal_version_and_expiry() {
    use vault::{Effect, Event::*, State, step};
    let s = root();
    let mut c = holder();
    let State::Lease { expires_at, .. } = s else {
        panic!()
    };
    assert_eq!(expires_at, c.auth.now + Duration::minutes(15));
    c.connection = id(5);
    assert_eq!(step(Some(s), Redeem, c), Err(ErrorCode::TargetMismatch));
    c = holder();
    c.connected = false;
    assert_eq!(step(Some(s), Redeem, c), Err(ErrorCode::Forbidden));
    c = holder();
    c.versions_current = false;
    assert_eq!(step(Some(s), Redeem, c), Err(ErrorCode::KeyChanged));
    for event in [Invalidate, Revoke] {
        let (revoked, effects) = step(Some(s), event, c).unwrap();
        assert_eq!(effects, [Effect::EndChildren, Effect::EndBatch]);
        assert!(step(Some(revoked), Redeem, c).is_err());
    }
    c = holder();
    for (now, due) in boundary(expires_at) {
        c.auth.now = now;
        assert_eq!(step(Some(s), Redeem, c).is_ok(), !due);
        assert_eq!(step(Some(s), Sweep, c).is_ok(), due);
        if due {
            assert_eq!(step(Some(s), Redeem, c), Err(ErrorCode::Expired))
        }
    }
}
#[test]
fn child_cannot_extend_or_outlive_root() {
    use vault::{Effect, Event::*, State, step};
    let s = root();
    let mut c = holder();
    let t = Target {
        connection: id(4),
        ..target()
    };
    let (_, effects) = step(Some(s), Grant(t), c).unwrap();
    let Effect::Child(child) = effects[0] else {
        panic!()
    };
    let State::Lease {
        expires_at,
        root: false,
        ..
    } = child
    else {
        panic!()
    };
    assert_eq!(expires_at, c.auth.now + Duration::minutes(15));
    let (later, _) = step(Some(s), Extend(target(), Minutes::Thirty), c).unwrap();
    assert!(
        matches!(later,State::Lease{expires_at:end,..} if end==expires_at+Duration::minutes(30))
    );
    assert!(step(Some(child), Extend(t, Minutes::Thirty), c).is_err());
    assert_eq!(
        step(Some(s), Extend(t, Minutes::Thirty), c),
        Err(ErrorCode::TargetMismatch)
    );
    c.connection = t.connection;
    assert!(step(Some(child), Redeem, c).is_ok());
    c.root_valid = false;
    assert!(step(Some(child), Redeem, c).is_err());
    assert!(step(Some(s), Grant(t), c).is_err());
    assert!(step(Some(s), Extend(target(), Minutes::Fifteen), c).is_err());
}
#[test]
fn canonical_request_digest() {
    let mut input = KeyRequestInput {
        refs: ["a/API", "b/OTHER"]
            .map(|s| KeyRef {
                r#ref: s.parse().unwrap(),
                version: 1.into(),
            })
            .to_vec(),
        target: target(),
        minutes: Minutes::Thirty,
        reason: "test".into(),
        issue: None,
        show: false,
    };
    let hash = |i: &KeyRequestInput| vault::digest(&[1; 32], i);
    let expected = hash(&input).unwrap();
    // Computed outside of this code from the format before `show` existed. Requests that
    // wait for an answer during an update must still match.
    assert_eq!(
        expected,
        [
            197, 211, 166, 20, 91, 212, 152, 39, 106, 109, 68, 60, 16, 207, 110, 37, 201, 216, 214,
            204, 255, 120, 143, 154, 184, 59, 254, 20, 156, 228, 83, 154
        ]
    );
    input.refs.reverse();
    assert_eq!(hash(&input).unwrap(), expected);
    for i in [
        KeyRequestInput {
            reason: "other".into(),
            ..input.clone()
        },
        KeyRequestInput {
            minutes: Minutes::Sixty,
            ..input.clone()
        },
        // Nobody can turn an approved call into a look at the key.
        KeyRequestInput {
            show: true,
            ..input.clone()
        },
        KeyRequestInput {
            issue: Some(id(5)),
            ..input.clone()
        },
        KeyRequestInput {
            target: Target {
                connection: id(5),
                ..target()
            },
            ..input.clone()
        },
    ] {
        assert_ne!(hash(&i).unwrap(), expected)
    }
    input.refs[0].version = 2.into();
    assert_ne!(hash(&input).unwrap(), expected);
    input.refs.push(input.refs[0].clone());
    assert_eq!(hash(&input), Err(ErrorCode::InvalidInput));
}

fn installation() -> oauth::Ctx {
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
fn active() -> oauth::State {
    use oauth::{Event::*, step};
    let c = installation();
    let s = step(None, Begin, c).unwrap().0;
    let s = step(Some(s), Confirm, c).unwrap().0;
    step(Some(s), Consume, c).unwrap().0
}
#[test]
fn device_is_single_use_human_and_proof_bound() {
    use oauth::{Event::*, State, step};
    let mut c = installation();
    let p = step(None, Begin, c).unwrap().0;
    let denied = step(Some(p), Deny, c).unwrap().0;
    assert_eq!(denied, State::Denied);
    assert!(step(Some(denied), Consume, c).is_err());
    c.human_authorized = false;
    assert_eq!(step(Some(p), Confirm, c), Err(ErrorCode::Forbidden));
    c = installation();
    let allowed = step(Some(p), Confirm, c).unwrap().0;
    assert!(step(Some(active()), Consume, c).is_err());
    for invalid in [
        oauth::Ctx {
            client_bound: false,
            ..c
        },
        oauth::Ctx {
            pkce_valid: false,
            ..c
        },
        oauth::Ctx {
            proof_valid: false,
            ..c
        },
    ] {
        assert_eq!(
            step(Some(allowed), Consume, invalid),
            Err(ErrorCode::Unauthenticated)
        );
    }
    for (now, due) in boundary(c.now + Duration::minutes(10)) {
        c.now = now;
        assert_eq!(step(Some(p), Sweep, c).is_ok(), due);
        assert_eq!(step(Some(allowed), Consume, c).is_ok(), !due);
        assert_eq!(step(Some(p), Confirm, c).is_ok(), !due);
    }
}
#[test]
fn refresh_coalesces_current_and_previous_then_revokes_reuse() {
    use oauth::{Effect::*, Event::*, State, step};
    let mut c = installation();
    let (rotated, effects) = step(Some(active()), Refresh(0), c).unwrap();
    assert_eq!(effects, [Rotate]);
    for i in 0..70 {
        assert_eq!(
            step(Some(rotated), Refresh(i % 2), c).unwrap(),
            (rotated, vec![ReplaySuccessor])
        );
    }
    for (now, due) in boundary(c.now + Duration::seconds(30)) {
        c.now = now;
        let (next, effects) = step(Some(rotated), Refresh(0), c).unwrap();
        assert_eq!(next == State::Revoked, due);
        assert_eq!(effects.contains(&InvalidateConnection), due);
        assert_eq!(step(Some(rotated), Sweep, c).is_ok(), due);
        let (current, effects) = step(Some(rotated), Refresh(1), c).unwrap();
        assert_eq!(effects.contains(&Rotate), due);
        if due {
            assert_eq!(
                step(Some(current), Refresh(0), c).unwrap().0,
                State::Revoked
            )
        }
    }
}
#[test]
fn invalid_refresh_cannot_revoke_another_family() {
    use oauth::{Event::*, State, step};
    let mut c = installation();
    let s = Some(active());
    assert_eq!(step(s, Refresh(1), c), Err(ErrorCode::Unauthenticated));
    assert_eq!(step(s, Logout, c).unwrap().0, State::Revoked);
    c.disabled = true;
    assert_eq!(step(s, Disable, c).unwrap().0, State::Revoked);
    c = installation();
    c.now += Duration::days(1);
    for invalid in [
        oauth::Ctx {
            proof_valid: false,
            ..c
        },
        oauth::Ctx {
            token_verified: false,
            ..c
        },
        oauth::Ctx {
            client_bound: false,
            ..c
        },
    ] {
        assert_eq!(
            step(s, Refresh(0), invalid),
            Err(ErrorCode::Unauthenticated)
        );
        assert_eq!(step(s, Logout, invalid), Err(ErrorCode::Unauthenticated));
    }
    for (now, due) in boundary(auth().now + Duration::days(30)) {
        c.now = now;
        assert_eq!(step(s, Refresh(0), c).unwrap().0 == State::Expired, due);
    }
}

#[test]
fn long_lease_durations_do_not_truncate() {
    use vault::{Event, State, step};
    for minutes in [Minutes::EightHours, Minutes::TwentyFourHours] {
        let (State::Lease { expires_at, .. }, _) =
            step(Some(root()), Event::Extend(target(), minutes), holder()).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            expires_at,
            auth().now + Duration::minutes(15 + i64::from(u16::from(minutes)))
        );
    }
}

/// What offers the steps of an issue asks the rule that takes them.
#[test]
fn a_person_is_offered_what_the_server_takes() {
    use Status::*;
    let all = [Triage, Backlog, Todo, InProgress, InReview, Done, Canceled];
    let to = |from, blocked| {
        let taken = |to: &Status| issue::takes(from, *to, blocked);
        all.into_iter().filter(taken).collect::<Vec<_>>()
    };
    for blocked in [false, true] {
        assert_eq!(to(Done, blocked), [Todo]);
        assert_eq!(to(Canceled, blocked), [Todo]);
        for from in [Triage, Backlog, Todo, InProgress, InReview] {
            let mut want = all.to_vec();
            want.retain(|s| *s != from && !(blocked && *s == InProgress));
            assert_eq!(to(from, blocked), want, "{from:?}");
        }
    }
}
