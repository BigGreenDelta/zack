//! What the map gets out of the rows of the server, and what it asks for besides them.
use super::*;
use crate::map::{End, Gate, World};
use crate::state::AgentTab;

const A2: &str = "00000000-0000-4000-8000-0000000000a2";
const S2: &str = "00000000-0000-4000-8000-0000000000b2";
const S3: &str = "00000000-0000-4000-8000-0000000000b3";
const K1: &str = "00000000-0000-4000-8000-0000000000c1";
const L1: &str = "00000000-0000-4000-8000-0000000000d1";
const T1: &str = "00000000-0000-4000-8000-0000000000e1";

fn before(now: DateTime<Utc>, seconds: i64) -> String {
    (now - Duration::seconds(seconds)).to_rfc3339()
}
/// The sample without its question, and with a session of the agent on the first issue.
fn working(now: DateTime<Utc>) -> Vec<Row> {
    let mut all = rows();
    all.retain(|r| r.kind != "request" && r.kind != "agent_session");
    all.push(session(S1, I1, now, 5));
    all
}
fn session(id: &str, issue: &str, now: DateTime<Utc>, ago: i64) -> Row {
    let data = json!({"id":id,"rev":"1","last_seen":before(now, ago),"since":before(now, 600),"acked":"0",
        "actor":A1,"connection":S1,"state":"working","issue":issue,"listener":true});
    row("agent_session", id, "1", data)
}
fn wrote(id: &str, issue: &str, at: String) -> Row {
    let data = json!({"id":id,"rev":"1","issue":issue,"author":A1,"at":at,"body":"Half way"});
    row("comment", id, "1", data)
}
fn collection(id: &str, slug: &str, leases: Value) -> Row {
    let data = json!({"id":id,"rev":"1","slug":slug,"owner":U1,"visible_to":[A1],"writers":[],"approvers":[U1],
        "keys":[],"leases":leases});
    row("key_collection", id, "1", data)
}
fn lease(refs: &[&str]) -> Value {
    let refs: Vec<Value> = refs
        .iter()
        .map(|r| json!({"ref":r,"version":"1"}))
        .collect();
    json!({"id":L1,"rev":"1","batch_id":K1,"root_id":L1,"target":{"actor":A1,"connection":S1},
        "refs":refs,"state":"active","expires_at":before(Utc::now(), -2500)})
}
fn mine(rows: Vec<Row>) -> Db {
    project(rows, today(), Some(U1.parse().unwrap()))
}

#[test]
fn a_comment_moves_the_work_it_is_about() {
    let now = Utc::now();
    let mut rows = working(now);
    rows.push(session(S3, I2, now, 5));
    let quiet = World::of(&mine(rows.clone()));
    rows.push(wrote(T1, I1, before(now, 3)));
    let db = mine(rows);
    let w = World::of(&db);
    let last = |w: &World, issue: &str| w.roads.iter().find(|r| r.issue == issue).unwrap().last;
    let ago = |at: Option<DateTime<Utc>>| (now - at.unwrap()).num_seconds();
    assert_eq!(ago(last(&w, "Z-42")), 3);
    assert_eq!(
        last(&w, "Z-44"),
        last(&quiet, "Z-44"),
        "nothing happened there"
    );
    // For the word "quiet" the agent counts and not the issue.
    assert!(db.agents.iter().all(|a| ago(a.heard) == 3));
}

/// Two sessions of one connection both count while they give signs, by the clock of the server.
#[test]
fn a_wrong_clock_drops_nobody() {
    let desktop = Utc::now();
    let now = desktop - Duration::minutes(10);
    let mut rows = working(now);
    rows.push(session(S3, I2, now, 10));
    let rows: Vec<Arc<Row>> = rows.into_iter().map(Arc::new).collect();
    let project = |now| {
        let mut db = project_rows(&rows, today(), None, &mut Built::default(), now);
        db.clock = Clock(Some((now, Instant::now())));
        World::of(&db)
    };
    let w = project(now);
    assert_eq!(w.count().0, 2);
    // Both ended without a word.
    let w = project(now + Duration::seconds(91));
    assert_eq!(w.count().0, 0);
    assert!(w.roads.iter().all(|r| r.silent.is_some()));
}

#[test]
fn a_key_has_the_issue_of_its_request() {
    let now = Utc::now();
    let request = |issue: Value| {
        row(
            "request",
            K1,
            "2",
            json!({"id":K1,"rev":"2","kind":"key","state":"approved","issue":issue,"from":A1,"to":U1,"url":"/request",
                "body":{"type":"key","batch_id":K1},"outcome":{"id":K1,"state":"approved","batch":{"minutes":60}}}),
        )
    };
    let road = |request: Row| {
        let mut rows = working(now);
        rows.push(session(S3, I2, now, 1));
        rows.push(collection(
            G1,
            "payments",
            json!([lease(&["payments/STRIPE"])]),
        ));
        rows.push(request);
        let w = World::of(&mine(rows));
        w.road("keys:codex-hetzner:Payments").unwrap().clone()
    };
    assert_eq!(road(request(json!(I1))).issue, "Z-42");
    for hidden in [Value::Null, json!(T1)] {
        let r = road(request(hidden));
        assert_eq!((r.issue.as_str(), r.bead), ("", None));
    }
}

#[test]
fn a_key_request_names_its_collection() {
    let mut rows = working(Utc::now());
    rows.push(collection(G1, "payments", json!([])));
    rows.push(row(
        "request",
        K1,
        "1",
        json!({"id":K1,"rev":"1","kind":"key","state":"pending","issue":I1,"from":A1,"to":U1,"url":"/request",
            "body":{"type":"key","batch_id":K1},
            "card":{"id":K1,"rev":"1","kind":"key","requester":A1,"subject":format!("request:{K1}"),"summary":"One key",
                "changes":[{"field":"access","after":{"refs":[{"ref":"payments/TOKEN","version":"1"}],"minutes":60}}],
                "target":{"actor":A1,"connection":S1},"url":"/request","recipient":U1}}),
    ));
    let w = World::of(&mine(rows));
    let road = w.road(&format!("ask:{K1}")).unwrap();
    assert_eq!(road.end, End::To("keys:Payments".into()));
    assert!(matches!(&road.gate, Gate::Ask { mine: true, .. }));
}

/// The vault lists one lease under each collection it has keys of.
#[test]
fn a_lease_in_two_collections_is_one_lease() {
    for refs in [["store/TOKEN", "mail/TOKEN"], ["mail/TOKEN", "store/TOKEN"]] {
        let mut rows = working(Utc::now());
        rows.push(collection(G1, "store", json!([lease(&refs)])));
        rows.push(collection(S2, "mail", json!([lease(&refs)])));
        let db = mine(rows);
        assert_eq!(db.leases.len(), 1, "one to revoke");
        let w = World::of(&db);
        for name in ["Store", "Mail"] {
            let road = w.road(&format!("keys:codex-hetzner:{name}")).unwrap();
            assert_eq!(road.title, "TOKEN", "{name}");
        }
    }
}

/// Work for whoever can do it names nobody. The receipt of the session says who has it.
#[test]
fn a_handover_goes_to_whoever_read_the_answer() {
    let now = Utc::now();
    let other = || {
        let data = json!({"id":A2,"rev":"1","enabled":true,"kind":"agent","name":"claude-macbook","handle":"claude-macbook",
            "capabilities":[],"targets":[{"connection":S2,"actor":A2,"enabled":true,"device_label":"MacBook Pro"}]});
        row("actor", A2, "1", data)
    };
    let world = |to: Value, receipt: Value, on: &str| {
        let mut rows = working(now);
        rows.push(other());
        rows.push(row(
            "request",
            Q1,
            "3",
            json!({"id":Q1,"rev":"3","kind":"handoff","state":"released","issue":I1,"from":A2,"to":to,"url":"/request",
                "body":{"type":"handoff","capability":"review"},"outcome":{"id":Q1,"state":"released"}}),
        ));
        let s = rows.iter_mut().find(|r| r.kind == "agent_session").unwrap();
        s.data["receipts"] = json!([receipt]);
        s.data["issue"] = json!(on);
        World::of(&mine(rows))
    };
    let read =
        json!({"request":Q1,"state":"working","at":before(now, 9),"working_at":before(now, 8)});
    let handed = format!("handed:{Q1}");
    let w = world(Value::Null, read.clone(), I1);
    assert_eq!(
        w.road(&handed).unwrap().end,
        End::Back("who:codex-hetzner".into())
    );
    assert!(!w.roads.iter().any(|r| r.id.starts_with("work:")));
    // Told is not read, another request is another request, and so is another issue.
    let told = json!({"request":Q1,"state":"delivered","at":before(now, 9)});
    let foreign =
        json!({"request":R1,"state":"working","at":before(now, 9),"working_at":before(now, 8)});
    for (receipt, on) in [(told, I1), (foreign, I1), (read, I2)] {
        let w = world(json!(A1), receipt, on);
        assert!(w.road(&handed).is_none());
        assert!(
            w.roads.iter().any(|r| r.id.starts_with("work:")),
            "ordinary work"
        );
    }
}

/// Who took such work stands on its card before anybody released it.
#[test]
fn a_claimed_handover_shows_who_took_it() {
    let mut rows = working(Utc::now());
    rows.push(row(
        "actor",
        A2,
        "1",
        json!({"id":A2,"rev":"1","enabled":true,"kind":"agent","name":"claude-macbook","handle":"claude-macbook",
            "capabilities":[],"targets":[{"connection":S2,"actor":A2,"enabled":true,"device_label":"MacBook Pro"}]}),
    ));
    rows.push(row(
        "request",
        Q1,
        "2",
        json!({"id":Q1,"rev":"2","kind":"handoff","state":"pending_release","issue":I1,"from":A1,"url":"/request",
            "body":{"type":"handoff","capability":"review","need":"Review"},
            "card":{"id":Q1,"rev":"2","kind":"handoff","requester":A1,"subject":format!("request:{Q1}"),"summary":"Review",
                "changes":[{"field":"claimant","after":A2}],"url":"/request","recipient":U1}}),
    ));
    let w = World::of(&mine(rows));
    let road = w.road(&format!("ask:{Q1}")).unwrap();
    assert_eq!(road.end, End::Back("who:claude-macbook".into()));
}

/// While somebody looks at the map, the window asks who is still there and which keys are open. An
/// agent that ended without a word is gone then, and keys that could not be read are not closed.
#[test]
fn an_open_map_asks_who_is_still_there() {
    let (origin, fake) = serve();
    let me = U1.parse::<Id>().unwrap().as_u128();
    let now = Utc::now();
    let asked = |op: &str| {
        let f = fake.lock().unwrap();
        f.seen.iter().filter(|s| s.line.ends_with(op)).count()
    };
    {
        let mut f = fake.lock().unwrap();
        f.who.insert("old-token".into(), [1, me, 3]);
        // On the first issue its question is where the work is, and the sample has a session of its own.
        f.more = vec![session(S3, I2, now, 5)];
        f.more.push(collection(G1, "payments", json!([])));
        f.quiet_reads = vec![
            (
                "directory",
                json!([{"id":A1,"sessions":[
                {"id":S3,"rev":"1","state":"idle","last_seen":before(now, 100),"listener":false}]}]),
            ),
            (
                "key.list",
                json!([{"id":G1,"leases":[lease(&["payments/TOKEN"])]}]),
            ),
        ];
    }
    let device = Device::new(&origin);
    device.sign_in_as(&origin, "old-token", [1, me, 3]);
    let mut ui = window(&device);
    let works = |w: &World| w.roads.iter().any(|r| r.id.starts_with("work:"));
    wait(&mut ui, "the work", |s| works(&World::of(&s.db)));
    assert_eq!(asked("/op/directory"), 0, "nobody looks at the map");
    let run = |ui: &mut Window, act: Act| ui.update(|s, tx| s.run(act, tx));
    run(&mut ui, Act::Go(Screen::Agents));
    run(&mut ui, Act::AgentTab(AgentTab::Map));
    let key = "keys:codex-hetzner:Payments";
    wait(&mut ui, "the last sign, and the key", |s| {
        let w = s.world();
        s.db.leases_read && w.road(key).is_some() && !works(&w)
    });
    assert_eq!(asked("/op/directory"), 1);

    let denied = ("old-token".into(), "/op/key.list", 403, "forbidden");
    fake.lock().unwrap().denied.push(denied);
    run(&mut ui, Act::AgentTab(AgentTab::Agents));
    run(&mut ui, Act::AgentTab(AgentTab::Map));
    wait(&mut ui, "a failed read", |s| s.vault_unavailable);
    assert!(!ui.state.db.leases_read);
    assert!(
        words(&mut ui)
            .iter()
            .any(|w| w.starts_with("Key access is unavailable"))
    );
    fake.lock().unwrap().denied.clear();
    run(&mut ui, Act::AgentTab(AgentTab::Agents));
    run(&mut ui, Act::AgentTab(AgentTab::Map));
    wait(&mut ui, "the key again", |s| {
        s.db.leases_read && s.world().road(key).is_some()
    });
    assert_eq!(ui.state.map.lights.len(), 0, "it was open all the time");
}
