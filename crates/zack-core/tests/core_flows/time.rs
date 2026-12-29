//! Time: one timer, rights, settled days, the work of agents and other programs.
use super::*;

fn ago(minutes: i64) -> Time {
    // Whole seconds, so that what comes back is the same text.
    let now = chrono::Utc::now().timestamp() - minutes * 60;
    chrono::DateTime::from_timestamp(now, 0).unwrap()
}
fn new(extra: Value) -> Value {
    edit(&id(), "0", extra)
}
fn edit(of: &str, expected: &str, extra: Value) -> Value {
    let mut entry = json!({"id":of,"expected":expected});
    for (k, v) in extra.as_object().unwrap() {
        entry[k] = v.clone();
    }
    json!({ "entry": entry })
}
/// Another save of the same entry.
fn again(entry: &Value, extra: Value) -> Value {
    edit(s(&entry["id"]), s(&entry["rev"]), extra)
}
async fn save(w: &World, who: Principal, input: Value) -> Value {
    w.ok(who, "time.save", input).await["entry"].clone()
}
async fn list(w: &World, who: Principal, input: Value) -> Value {
    w.ok(who, "time.list", input).await
}
fn at(v: &Value) -> Time {
    serde_json::from_value(v.clone()).unwrap()
}
async fn project(w: &World) -> String {
    customer(w, w.ada).await.0
}

#[tokio::test]
async fn one_timer_runs_and_the_next_one_ends_it() {
    let w = World::new().await;
    let place = project(&w).await;
    let issue = w
        .issue_with(w.ada, json!({"title":"Call","project":place}))
        .await;
    let first = save(
        &w,
        w.bob,
        new(json!({"issue":issue["id"],"start":ago(60),"zone":"Europe/Berlin"})),
    )
    .await;
    assert_eq!(
        (&first["project"], &first["timer"], first.get("end")),
        (&json!(place), &json!(true), None)
    );
    // The zone is known from now on, and a clock that is moments ahead still means now.
    let moments = ago(0) + chrono::Duration::seconds(30);
    let second = save(&w, w.bob, new(json!({"note":"Mail","start":moments}))).await;
    assert!(at(&second["start"]) <= chrono::Utc::now());
    let all = list(&w, w.bob, json!({})).await;
    assert_eq!(all["total_count"], 2);
    let ended = &all["items"][1];
    assert_eq!(
        (&ended["id"], &ended["cut"], &ended["end"]),
        (&first["id"], &json!(true), &second["start"])
    );
    assert_eq!(
        list(&w, w.bob, json!({"running":true})).await["items"][0]["id"],
        second["id"]
    );
    // Everybody has their own.
    save(&w, w.ada, new(json!({}))).await;
    let mine = list(&w, w.bob, json!({"running":true})).await;
    assert_eq!(mine["total_count"], 1);
    // Stop, let it go on, and take the stop back.
    let stopped = save(&w, w.bob, again(&second, json!({"end":soon(0)}))).await;
    assert!(stopped["end"].is_string());
    let event = w.last_event(w.bob, "time.save").await;
    w.undo(w.bob, &event).await.unwrap();
    let on = list(&w, w.bob, json!({"running":true})).await;
    assert_eq!(on["items"][0]["id"], second["id"]);
    // The first cannot go on while this one runs.
    let back = again(ended, json!({ "end": null }));
    assert_eq!(w.err(w.bob, "time.save", back).await, InvalidTransition);
    // The start was the save that made it, so taking that back removes the entry.
    let made = w
        .ok(
            w.bob,
            "event.list",
            json!({"subject":format!("time_entry:{}", s(&first["id"]))}),
        )
        .await;
    let made = made["items"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(w.undo(w.bob, &made).await, Err(StaleRevision));
}

/// Two devices were offline. Whatever arrives first, the hours are the same in the end.
#[tokio::test]
async fn the_order_in_which_devices_come_back_does_not_matter() {
    let w = World::new().await;
    // Device one: 8:00 A, 9:30 B, stop B at 10:30. Device two: 9:00 C, stop at 10:00.
    let [a, b, c]: [&str; 3] = ["A", "B", "C"];
    let start = |ids: &[String; 3], n: usize, m: i64| {
        let name = [a, b, c][n];
        edit(&ids[n], "0", json!({"start":ago(m),"note":name}))
    };
    let stop = |ids: &[String; 3], n: usize, m: i64| edit(&ids[n], "1", json!({"end":ago(m)}));
    let mut seen: Vec<Vec<(String, i64)>> = vec![];
    for order in [
        [0, 0, 0, 1, 1],
        [1, 1, 0, 0, 0],
        [0, 1, 0, 1, 0],
        [1, 0, 1, 0, 0],
    ] {
        let who = w.actor(&id(), None, &[]).await;
        let ids = [id(), id(), id()];
        let one = [start(&ids, 0, 180), start(&ids, 1, 90), stop(&ids, 1, 30)];
        let two = [start(&ids, 2, 120), stop(&ids, 2, 60)];
        let mut devices = [
            one.into_iter().collect::<Vec<_>>().into_iter(),
            two.into_iter().collect::<Vec<_>>().into_iter(),
        ];
        for device in order {
            save(&w, who, devices[device].next().unwrap()).await;
            let open = list(&w, who, json!({"running":true})).await;
            assert!(open["total_count"].as_u64().unwrap() <= 1, "{order:?}");
        }
        let all = list(&w, who, json!({})).await;
        assert_eq!(all["total_count"], 3, "nothing is lost");
        let hours = all["items"].as_array().unwrap().iter().map(|e| {
            let spent = at(&e["end"]) - at(&e["start"]);
            (s(&e["note"]).to_owned(), (spent.num_seconds() + 30) / 60)
        });
        seen.push(hours.collect());
    }
    let wanted = vec![("B".into(), 60), ("C".into(), 30), ("A".into(), 60)];
    for hours in seen {
        assert_eq!(hours, wanted);
    }
}

#[tokio::test]
async fn two_stops_count_once_and_the_earlier_one_holds() {
    let w = World::new().await;
    let one = save(&w, w.bob, new(json!({"start":ago(60)}))).await;
    let stop = |m: i64| again(&one, json!({"end":ago(m)}));
    save(&w, w.bob, stop(10)).await;
    let end = ago(20);
    let two = save(&w, w.bob, again(&one, json!({ "end": end }))).await;
    assert_eq!(at(&two["end"]), end);
    // The later one changes nothing, and it is no error for whoever sent it.
    let three = save(&w, w.bob, stop(5)).await;
    assert_eq!(at(&three["end"]), end);
    // Somebody who knows what stands there corrects it by hand.
    let four = save(&w, w.bob, again(&three, json!({"end":ago(5)}))).await;
    assert_eq!(four["rev"], "4");
}

#[tokio::test]
async fn a_day_has_as_many_hours_as_the_clock_gives_it() {
    let w = World::new().await;
    for (day, start, end, hours, offsets) in [
        (
            "2026-10-25",
            "2026-10-24T22:00:00Z",
            "2026-10-25T23:00:00Z",
            25,
            (120, 60),
        ),
        (
            "2026-03-29",
            "2026-03-28T23:00:00Z",
            "2026-03-29T22:00:00Z",
            23,
            (60, 120),
        ),
    ] {
        let e = save(
            &w,
            w.bob,
            new(json!({"start":start,"end":end,"zone":"Europe/Berlin"})),
        )
        .await;
        assert_eq!((&e["day"], &e["timer"]), (&json!(day), &json!(false)));
        assert_eq!(
            (&e["offset"], &e["end_offset"]),
            (&json!(offsets.0), &json!(offsets.1))
        );
        let day = list(&w, w.bob, json!({"from":day,"to":day})).await;
        assert_eq!(day["sums"][0]["seconds"], hours * 3600);
    }
    for (what, input) in [
        (
            "no such zone",
            json!({"start":ago(9),"end":ago(1),"zone":"Mars/Olympus"}),
        ),
        (
            "tomorrow",
            json!({"start":soon(3 * 1440),"end":soon(3 * 1440 + 5)}),
        ),
        ("backwards", json!({"start":ago(1),"end":ago(9)})),
        ("nobody's project", json!({"project":id()})),
        ("nobody's issue", json!({"issue":id()})),
        ("no agent worked it", json!({"agent":true,"end":soon(0)})),
    ] {
        assert_eq!(
            w.err(w.bob, "time.save", new(input)).await,
            InvalidInput,
            "{what}"
        );
    }
}

#[tokio::test]
async fn hours_stay_between_the_person_and_the_admins() {
    let w = World::new().await;
    let place = project(&w).await;
    let set = json!({"project":{"id":place,"expected":"0","billable":true,"rate_cents":9000,"budget_minutes":600}});
    assert_eq!(w.err(w.bob, "time.save", set.clone()).await, Forbidden);
    w.ok(w.ada, "time.save", set).await;
    let spent = json!({"project":place,"note":"Plans","start":ago(120),"end":ago(60)});
    let mine = save(&w, w.bob, new(spent.clone())).await;
    assert_eq!(
        (&mine["billable"], mine.get("rate_cents")),
        (&json!(true), None)
    );
    let hers = save(&w, w.ada, new(spent)).await;
    assert_eq!(hers["rate_cents"], 9000);

    let team = list(&w, w.ada, json!({"team":true})).await;
    assert_eq!(team["total_count"], 2);
    assert_eq!(team["sums"][0]["cents"], 9000);
    let own = list(&w, w.bob, json!({})).await;
    assert_eq!(
        (&own["total_count"], own["sums"][0].get("cents")),
        (&json!(1), None)
    );
    // A new rate is for new hours.
    w.ok(
        w.ada,
        "time.save",
        json!({"project":{"id":place,"expected":"1","rate_cents":12000}}),
    )
    .await;
    let team = list(&w, w.ada, json!({"team":true,"company":" example gmbh "})).await;
    assert_eq!(
        (&team["total_count"], &team["sums"][0]["cents"]),
        (&json!(2), &json!(9000))
    );
    assert_eq!(
        list(&w, w.ada, json!({"team":true,"company":"Nobody"})).await["total_count"],
        0
    );

    // Bob knows nothing of hers, by no way.
    for input in [json!({"team":true}), json!({"person":w.ada.actor})] {
        assert_eq!(w.err(w.bob, "time.list", input).await, Forbidden);
    }
    let touch = again(&hers, json!({"note":"x"}));
    assert_eq!(w.err(w.bob, "time.save", touch).await, NotFound);
    // She sees his and leaves them as they are.
    let touch = again(&mine, json!({"note":"x"}));
    assert_eq!(w.err(w.ada, "time.save", touch).await, Forbidden);
    let known = |r: &Replica| format!("{:?}", r.rows);
    let bob = known(&snapshot(&w, w.bob, 100).await);
    assert!(bob.contains(s(&mine["id"])) && !bob.contains(s(&hers["id"])));
    assert!(!bob.contains("9000") && !bob.contains("12000") && !bob.contains("budget"));
    let events = w
        .ok(w.bob, "event.list", json!({"limit":100}))
        .await
        .to_string();
    assert!(
        !events.contains(s(&hers["id"])) && !events.contains("9000") && !events.contains("12000")
    );
    let ada = known(&snapshot(&w, w.ada, 100).await);
    assert!(ada.contains(s(&mine["id"])) && ada.contains("12000"));
}

/// Both ways it can happen: the issue was private, or it became so.
#[tokio::test]
async fn time_never_names_an_issue_that_is_hidden() {
    let w = World::new().await;
    let place = project(&w).await;
    let title = "Canary";
    let secret = w
        .issue_with(
            w.bob,
            json!({"title":title,"project":place,"scope":"private"}),
        )
        .await;
    let start = snapshot(&w, w.ada, 100).await;
    let input = json!({"issue":secret["id"],"note":title,"start":ago(60),"end":ago(30)});
    let mine = save(&w, w.bob, new(input)).await;
    assert_eq!(
        (&mine["issue"], &mine["note"]),
        (&secret["id"], &json!(title))
    );
    let shared = w
        .issue_with(w.ada, json!({"title":"Shared","project":place}))
        .await;
    let input = json!({"issue":shared["id"],"note":"Later hidden","start":ago(29),"end":ago(20)});
    let later = save(&w, w.bob, new(input)).await;
    let known = list(&w, w.ada, json!({"team":true})).await.to_string();
    assert!(
        known.contains("Later hidden")
            && !known.contains(title)
            && !known.contains(s(&secret["id"]))
    );
    // His hours count, and nobody finds them by asking for the issue.
    let asked = list(&w, w.ada, json!({"team":true,"issue":secret["id"]})).await;
    assert_eq!(
        (&asked["total_count"], &asked["sums"]),
        (&json!(0), &json!([]))
    );
    let team = list(&w, w.ada, json!({"team":true})).await;
    assert_eq!(team["sums"][0]["seconds"], 39 * 60);
    let caught_up = delta(&w, w.ada, &start).await.unwrap();
    let events = w.ok(w.ada, "event.list", json!({"limit":100})).await;
    for told in [format!("{:?}", caught_up.rows), events.to_string()] {
        assert!(told.contains(s(&mine["id"])), "that he worked is known");
        assert!(
            !told.contains(title) && !told.contains(s(&secret["id"])),
            "{told}"
        );
    }
    // Ada hides what Bob worked on. He keeps the hours and loses the name.
    w.narrow(&shared, "private").await;
    let bob = snapshot(&w, w.bob, 100).await;
    for told in [
        format!("{:?}", bob.rows),
        list(&w, w.bob, json!({})).await.to_string(),
        w.ok(w.bob, "event.list", json!({"limit":100}))
            .await
            .to_string(),
    ] {
        assert!(
            !told.contains("Later hidden") && !told.contains(s(&shared["id"])),
            "{told}"
        );
        assert!(told.contains(s(&later["id"])));
    }
}

#[tokio::test]
async fn an_agent_works_on_its_own_account() {
    let w = World::new().await;
    let place = project(&w).await;
    let price = json!({"project":{"id":place,"expected":"0","billable":true,"rate_cents":100}});
    w.ok(w.ada, "time.save", price).await;
    let issue = w
        .issue_with(
            w.ada,
            json!({"title":"Build","project":place,"assignee":w.ada_agent.actor}),
        )
        .await;
    let seat = id();
    let beat = |state: &str| json!({"session_id":seat,"state":state,"listener":true});
    let noted = json!({"agent":true});
    w.ok(w.ada_agent, "session.beat", beat("working")).await;
    assert_eq!(
        list(&w, w.ada, noted.clone()).await["total_count"],
        0,
        "nothing is in progress"
    );
    let go = json!({"id":issue["id"],"expected":"1","status":"in_progress"});
    w.ok(w.ada_agent, "issue.transition", go).await;
    for _ in 0..3 {
        w.ok(w.ada_agent, "session.beat", beat("working")).await;
    }
    let work = list(&w, w.ada, noted.clone()).await;
    assert_eq!(work["total_count"], 1);
    let entry = &work["items"][0];
    assert_eq!(
        (
            &entry["person"],
            &entry["author"],
            &entry["issue"],
            &entry["billable"],
            &entry["timer"]
        ),
        (
            &json!(w.ada.actor),
            &json!(w.ada_agent.actor),
            &issue["id"],
            &json!(false),
            &json!(false)
        )
    );
    // Her own timer has nothing to do with it.
    save(&w, w.ada, new(json!({}))).await;
    assert_eq!(
        list(&w, w.ada, json!({"running":true})).await["total_count"],
        2
    );
    // A short pause belongs to the work.
    w.ok(w.ada_agent, "session.beat", beat("idle")).await;
    assert!(list(&w, w.ada, noted.clone()).await["items"][0]["end"].is_string());
    w.ok(w.ada_agent, "session.beat", beat("working")).await;
    let work = list(&w, w.ada, noted.clone()).await;
    assert_eq!(
        (&work["total_count"], work["items"][0].get("end")),
        (&json!(1), None)
    );
    // It falls silent. What it did ends with its last word.
    w.sql("UPDATE time_entries SET started_at=now()-interval '2 hours' WHERE workspace_id=$1 AND agent").await;
    w.sql("UPDATE agent_sessions SET last_seen=now()-interval '1 hour' WHERE workspace_id=$1")
        .await;
    assert_eq!(
        sweep::sweep_workspace(&w.core, w.ws).await.unwrap().silent,
        1
    );
    let entry = list(&w, w.ada, noted.clone()).await["items"][0].clone();
    let spent = at(&entry["end"]) - at(&entry["start"]);
    assert_eq!(spent.num_minutes(), 60);

    // Nobody else turns it into hours of a person, least of all the agent.
    let take = again(&entry, json!({"agent":false}));
    w.trust(w.ada_agent, true).await;
    assert_eq!(
        w.err(w.ada_agent, "time.save", take.clone()).await,
        Forbidden
    );
    assert_eq!(w.err(w.bob, "time.save", take.clone()).await, NotFound);
    let taken = save(&w, w.ada, take).await;
    assert_eq!(
        (&taken["agent"], &taken["billable"]),
        (&json!(false), &json!(true))
    );
    let event = w.last_event(w.ada, "time.save").await;
    w.undo(w.ada, &event).await.unwrap();
    let given = list(&w, w.ada, noted).await;
    assert_eq!(
        (&given["total_count"], &given["items"][0]["billable"]),
        (&json!(1), &json!(false))
    );
}

/// It does not run on until the next beat, and a session that still names the issue starts nothing.
#[tokio::test]
async fn the_time_of_an_agent_ends_with_its_issue() {
    let w = World::new().await;
    let noted = json!({"agent":true});
    let running = json!({"agent":true,"running":true});
    let seat = id();
    let beat = |issue: &Value| json!({"session_id":seat,"state":"working","listener":true,"issue":issue["id"]});
    let count = async |of: &Value| list(&w, w.ada, of.clone()).await["total_count"].clone();
    let begin = async || {
        let fields = json!({"title":"Build","assignee":w.ada_agent.actor});
        let issue = w.issue_with(w.ada, fields).await;
        let go = json!({"id":issue["id"],"expected":issue["rev"],"status":"in_progress"});
        w.ok(w.ada_agent, "issue.transition", go).await;
        w.ok(w.ada_agent, "session.beat", beat(&issue)).await;
        w.ok(
            w.ada,
            "issue.get",
            json!({"ref":format!("issue:{}", issue["id"].as_str().unwrap())}),
        )
        .await
    };
    let given = begin().await;
    assert_eq!(count(&running).await, 1);
    // Another change of the issue ends nothing.
    let patch = json!({"id":given["id"],"expected":given["rev"],"patch":{"title":"Build it"}});
    let given = w.ok(w.ada, "issue.update", patch).await["value"].clone();
    assert_eq!(count(&running).await, 1);
    let patch = json!({"id":given["id"],"expected":given["rev"],"patch":{"assignee":w.ada.actor}});
    w.ok(w.ada, "issue.update", patch).await;
    assert_eq!(count(&running).await, 0);
    w.ok(w.ada_agent, "session.beat", beat(&given)).await;
    assert_eq!(
        (count(&running).await, count(&noted).await),
        (json!(0), json!(1))
    );

    let accepted = begin().await;
    assert_eq!(count(&running).await, 1);
    let done = json!({"id":accepted["id"],"expected":accepted["rev"],"status":"done"});
    w.ok(w.ada, "issue.transition", done).await;
    assert_eq!(count(&running).await, 0);
    w.ok(w.ada_agent, "session.beat", beat(&accepted)).await;
    assert_eq!(
        (count(&running).await, count(&noted).await),
        (json!(0), json!(2))
    );
}

#[tokio::test]
async fn an_agent_notes_time_for_its_person() {
    let w = World::new().await;
    let place = project(&w).await;
    let price = json!({"project":{"id":place,"expected":"0","billable":true}});
    w.ok(w.ada, "time.save", price).await;
    let hers = save(
        &w,
        w.ada,
        new(json!({"note":"Diary","start":ago(60),"end":ago(50)})),
    )
    .await;
    let spent = json!({"project":place,"start":ago(40),"end":ago(10)});
    let mut paid = spent.clone();
    paid["billable"] = json!(true);
    assert_eq!(w.err(w.ada_agent, "time.save", new(paid)).await, Forbidden);
    let noted = save(&w, w.ada_agent, new(spent)).await;
    assert_eq!(
        (&noted["person"], &noted["author"], &noted["billable"]),
        (
            &json!(w.ada.actor),
            &json!(w.ada_agent.actor),
            &json!(false)
        )
    );
    // Without the private grant it reads back only that.
    let known = list(&w, w.ada_agent, json!({})).await;
    assert_eq!(
        (&known["total_count"], &known["items"][0]["id"]),
        (&json!(1), &noted["id"])
    );
    assert!(!format!("{:?}", snapshot(&w, w.ada_agent, 100).await.rows).contains("Diary"));
    w.trust(w.ada_agent, true).await;
    assert_eq!(list(&w, w.ada_agent, json!({})).await["total_count"], 2);
    let touch = again(&hers, json!({"note":"x"}));
    assert_eq!(w.err(w.ada_agent, "time.save", touch).await, Forbidden);
    // It stops the timer of its person, and nothing more.
    let timer = save(&w, w.ada, new(json!({"start":ago(5)}))).await;
    let both = again(&timer, json!({"end":soon(0),"note":"x"}));
    assert_eq!(w.err(w.ada_agent, "time.save", both).await, Forbidden);
    let stopped = save(&w, w.ada_agent, again(&timer, json!({"end":soon(0)}))).await;
    assert!(stopped["end"].is_string());
    // She says that it counts.
    let sure = save(&w, w.ada, again(&noted, json!({"billable":true}))).await;
    assert_eq!(sure["billable"], true);
    // Behind the switch it asks first.
    w.policy(w.ada_agent, json!({"commit":false})).await;
    assert_eq!(
        w.err(w.ada_agent, "time.save", new(json!({}))).await,
        Forbidden
    );
}

#[tokio::test]
async fn settled_days_stay_as_they_are() {
    let w = World::new().await;
    let day = "2026-11-10";
    let hour = |h: u32| format!("{day}T{h:02}:00:00Z");
    let old = save(
        &w,
        w.bob,
        new(json!({"start":hour(9),"end":hour(10),"zone":"UTC"})),
    )
    .await;
    let event = w.last_event(w.bob, "time.save").await;
    let other = save(&w, w.ada, new(json!({"start":hour(9),"end":hour(10)}))).await;
    let before = snapshot(&w, w.bob, 100).await;
    let lock = id();
    let settle =
        |open: bool| json!({"lock":{"id":lock,"person":w.bob.actor,"until":day,"archived":open}});
    assert_eq!(w.err(w.bob, "time.save", settle(false)).await, Forbidden);
    w.ok(w.ada, "time.save", settle(false)).await;
    assert_eq!(
        delta(&w, w.bob, &before).await.unwrap_err(),
        CursorExpired,
        "every copy reloads"
    );
    let now = list(&w, w.bob, json!({"from":day})).await;
    assert_eq!(
        (&now["items"][0]["locked"], &now["locks"][0]["until"]),
        (&json!(true), &json!(day))
    );
    for change in [
        json!({"note":"x"}),
        json!({"billable":true}),
        json!({"archived":true}),
        json!({"start":ago(9),"end":ago(5)}),
        json!({"end":hour(11)}),
    ] {
        let input = again(&old, change);
        assert_eq!(
            w.err(w.bob, "time.save", input.clone()).await,
            InvalidTransition,
            "{input}"
        );
    }
    let late = new(json!({"start":hour(12),"end":hour(13)}));
    assert_eq!(
        w.err(w.bob, "time.save", late.clone()).await,
        InvalidTransition
    );
    let fresh = save(&w, w.bob, new(json!({"start":ago(9),"end":ago(5)}))).await;
    let into = again(&fresh, json!({"start":hour(12),"end":hour(13)}));
    assert_eq!(w.err(w.bob, "time.save", into).await, InvalidTransition);
    assert_eq!(w.undo(w.bob, &event).await, Err(InvalidTransition));
    // Hers are open, and his are again once she says so.
    save(&w, w.ada, again(&other, json!({"note":"x"}))).await;
    w.ok(w.ada, "time.save", settle(true)).await;
    save(&w, w.bob, late).await;
}

#[tokio::test]
async fn another_program_brings_its_hours_once() {
    let w = World::new().await;
    let place = project(&w).await;
    let row = |n: u32, person: Principal, note: &str| {
        json!({"external_ref":format!("clockify:{n}"),"person":person.actor,"project":place,"note":note,
            "start":"2026-11-10T09:00:00Z","end":"2026-11-10T10:00:00Z","billable":true,"rate_cents":5000,"currency":"EUR"})
    };
    let bring = |dry: bool, rows: Value| json!({"import":{"dry_run":dry,"zone":"Europe/Berlin","rows":rows}});
    let rows = json!([row(1, w.ada, "One"), row(2, w.bob, "Two")]);
    let done = |v: Value| {
        ["created", "updated", "unchanged", "locked"].map(|k| v["import"][k].as_u64().unwrap())
    };
    let count = "SELECT count(*) FROM time_entries WHERE workspace_id=$1";
    let dry = w.ok(w.ada, "time.save", bring(true, rows.clone())).await;
    assert_eq!((done(dry), w.count(count).await), ([2, 0, 0, 0], 0));
    let first = w.ok(w.ada, "time.save", bring(false, rows.clone())).await;
    assert_eq!(done(first), [2, 0, 0, 0]);
    let second = w.ok(w.ada, "time.save", bring(false, rows)).await;
    assert_eq!((done(second), w.count(count).await), ([0, 0, 2, 0], 2));
    // The table that Clockify exports has no IDs, and it is the same hour all the same.
    let mut table = row(1, w.ada, "One");
    table["external_ref"] = json!("clockify-csv:a");
    let same = w.ok(w.ada, "time.save", bring(false, json!([table]))).await;
    assert_eq!((done(same), w.count(count).await), ([0, 1, 0, 0], 2));
    // What somebody removed here stays removed, also when the other program changes it.
    let his = list(&w, w.bob, json!({})).await["items"][0].clone();
    assert_eq!(
        (&his["day"], &his["note"]),
        (&json!("2026-11-10"), &json!("Two"))
    );
    save(&w, w.bob, again(&his, json!({"archived":true}))).await;
    let rows = json!([row(1, w.ada, "One more"), row(2, w.bob, "Two more")]);
    let third = w.ok(w.ada, "time.save", bring(false, rows)).await;
    assert_eq!(done(third), [0, 2, 0, 0]);
    assert_eq!(list(&w, w.bob, json!({})).await["total_count"], 0);
    let hers = list(&w, w.ada, json!({"team":true})).await;
    assert_eq!(
        (&hers["total_count"], &hers["sums"][0]["cents"]),
        (&json!(1), &json!(5000))
    );
    // Nobody but an admin brings the hours of others, and a stranger's row says nothing.
    let theirs = bring(false, json!([row(3, w.ada, "Hers")]));
    assert_eq!(w.err(w.bob, "time.save", theirs).await, Forbidden);
    let theirs = bring(false, json!([row(1, w.bob, "Mine now")]));
    assert_eq!(w.err(w.bob, "time.save", theirs).await, InvalidInput);
    let own = bring(false, json!([row(4, w.bob, "Mine")]));
    assert_eq!(done(w.ok(w.bob, "time.save", own).await), [1, 0, 0, 0]);
    let settle = json!({"lock":{"id":id(),"until":"2026-11-30"}});
    w.ok(w.ada, "time.save", settle).await;
    let late = bring(
        false,
        json!([row(1, w.ada, "Changed"), row(5, w.ada, "New")]),
    );
    assert_eq!(done(w.ok(w.ada, "time.save", late).await), [0, 0, 0, 2]);
}

/// The archive of v1 becomes entries, projects with a rate and settled weeks, once.
#[tokio::test]
async fn the_hours_of_the_first_version_come_back_once() {
    use zack_core::migrate_v1::hours::migrate_v1_hours;
    let w = World::new().await;
    let place = project(&w).await;
    let issue = w
        .issue_with(
            w.bob,
            json!({"title":"Quiet","project":place,"scope":"private"}),
        )
        .await;
    let (kept, week) = (id(), id());
    let entry = |of: &str, who: Id, more: Value| {
        let mut data = json!({"id":of,"actor_id":who,"created_by":who,"project_id":place,"description":" Call ",
            "started_at":"2026-03-28T23:30:00+00:00","ended_at":"2026-03-29T01:30:00+00:00","billable":true,"rate_cents":8000});
        for (k, v) in more.as_object().unwrap() {
            data[k] = v.clone();
        }
        ("time_entry", of.to_owned(), data)
    };
    let archive = [
        entry(
            &kept,
            w.bob.actor,
            json!({"task_id":issue["id"],"external_ref":"clockify:old"}),
        ),
        entry(&id(), w.ada.actor, json!({"project_id":id()})),
        entry(&id(), w.ada.actor, json!({"ended_at":null})),
        entry(&id(), uuid::Uuid::new_v4(), json!({})),
        (
            "project",
            place.clone(),
            json!({"id":place,"billable":true,"hourly_rate_cents":null,"budget_minutes":600}),
        ),
        (
            "time_settings",
            id(),
            json!({"currency":"CHF","default_rate_cents":7000,"locked_until":"2026-01-31"}),
        ),
        (
            "time_week",
            week,
            json!({"actor_id":w.bob.actor,"week":"2026-03-23","state":"approved"}),
        ),
        (
            "time_week",
            id(),
            json!({"actor_id":w.ada.actor,"week":"2026-03-23","state":"open"}),
        ),
        (
            "time_week",
            id(),
            json!({"actor_id":w.ada.actor,"week":"2026-03-30","state":"submitted"}),
        ),
    ];
    for (table, of, data) in archive {
        sqlx::query("INSERT INTO legacy_records(workspace_id,id,source_table,source_id,data) VALUES($1,$2,$3,$4,$5)")
            .bind(w.ada.workspace)
            .bind(uuid::Uuid::new_v4())
            .bind(table)
            .bind(of)
            .bind(data)
            .execute(&w.admin)
            .await
            .unwrap();
    }
    let run = async |apply| {
        migrate_v1_hours(&w.admin, w.ada.workspace, "Europe/Berlin", apply)
            .await
            .unwrap()
    };
    let count = "SELECT count(*) FROM time_entries WHERE workspace_id=$1";
    let dry = run(false).await;
    assert_eq!((dry.applied, w.count(count).await), (false, 0));
    let first = run(true).await;
    assert_eq!(
        (first.entries.found, first.entries.created, first.minutes),
        (4, 2, 240)
    );
    assert_eq!(
        (first.without_person, first.running, first.without_place),
        (1, 1, 1)
    );
    assert_eq!((first.projects.created, first.settled.created), (1, 3));
    assert_eq!((dry.entries.created, dry.minutes), (2, 240));
    let again = run(true).await;
    assert_eq!((again.entries.created, again.entries.already_there), (0, 2));
    assert_eq!((again.projects.created, again.settled.created), (0, 0));

    // The day is the one in Berlin, in the night in which the clocks change.
    let his = list(&w, w.bob, json!({})).await["items"][0].clone();
    assert_eq!(
        (&his["day"], &his["note"], &his["issue"], &his["locked"]),
        (
            &json!("2026-03-29"),
            &json!("Call"),
            &issue["id"],
            &json!(true)
        )
    );
    assert_eq!(his["old"], true);
    let own = save(&w, w.bob, new(json!({"start":ago(30),"end":ago(20)}))).await;
    assert_ne!(own["old"], true);
    let waits = list(&w, w.ada, json!({"team":true})).await["locks"].to_string();
    assert_eq!(waits.matches("handed_in").count(), 1);
    // Nobody else reads what was private.
    let all = list(&w, w.ada, json!({"team":true,"person":w.bob.actor})).await;
    let seen = &all["items"][0];
    assert_eq!((seen.get("issue"), seen.get("note")), (None, None));
    assert_eq!(
        (&all["sums"][0]["cents"], &all["sums"][0]["currency"]),
        (&json!(16000), &json!("CHF"))
    );
}

/// What a copy hears step by step is what it gets anew.
#[tokio::test]
async fn copies_of_the_hours_agree() {
    let w = World::new().await;
    let place = project(&w).await;
    let secret = w
        .issue_with(
            w.bob,
            json!({"title":"Quiet","project":place,"scope":"private"}),
        )
        .await;
    let everyone = [w.ada, w.ada_agent, w.bob, w.bob_agent];
    let mut copies = vec![];
    for who in everyone {
        copies.push(snapshot(&w, who, 100).await);
    }
    let (one, two) = (id(), id());
    let steps = [
        (
            w.ada,
            json!({"project":{"id":place,"expected":"0","billable":true,"rate_cents":100}}),
        ),
        (
            w.bob,
            edit(
                &one,
                "0",
                json!({"issue":secret["id"],"note":"Quiet","start":ago(60)}),
            ),
        ),
        (
            w.bob,
            edit(&two, "0", json!({"project":place,"start":ago(30)})),
        ),
        (w.bob, edit(&two, "1", json!({"end":ago(10)}))),
        (w.bob, edit(&one, "2", json!({"issue":null}))),
        (w.bob, edit(&two, "2", json!({"archived":true}))),
        (w.bob, edit(&two, "3", json!({"archived":false}))),
        (w.bob_agent, new(json!({"start":ago(5)}))),
        (w.ada, new(json!({"note":"Hers"}))),
    ];
    for (who, input) in steps {
        w.ok(who, "time.save", input.clone()).await;
        for (reader, copy) in everyone.into_iter().zip(&mut copies) {
            let fresh = snapshot(&w, reader, 100).await;
            *copy = delta(&w, reader, copy).await.unwrap();
            assert_eq!(copy.rows, fresh.rows, "{input}");
        }
    }
    let brief = w.ok(w.bob, "prime", json!({"since":"1"})).await;
    assert!(
        !brief.to_string().contains("time_"),
        "hours are no news: {brief}"
    );
}

/// Work in a project that stepped aside brings it back, and time is work.
#[tokio::test]
async fn time_wakes_a_quiet_project() {
    let w = World::new().await;
    let place = project(&w).await;
    let away = "UPDATE projects SET archived_at=now(),quiet_at=now() WHERE workspace_id=$1";
    w.sql(away).await;
    save(&w, w.bob, new(json!({ "project": place }))).await;
    let back = "SELECT count(*) FROM projects WHERE workspace_id=$1 AND archived_at IS NULL";
    assert_eq!(w.count(back).await, 1);
}

fn minutes(list: &Value) -> i64 {
    let all = list["sums"].as_array().unwrap().iter();
    all.map(|s| s["seconds"].as_i64().unwrap()).sum::<i64>() / 60
}
/// What a project costs from now on.
async fn price(w: &World, place: &str, rev: &str, more: Value) {
    let mut input = json!({"id":place,"expected":rev,"billable":true});
    for (k, v) in more.as_object().unwrap() {
        input[k] = v.clone();
    }
    w.ok(w.ada, "time.save", json!({ "project": input })).await;
}

/// Somebody agreed to pay for these hours. An agent adds some and stops a timer, and that is all.
#[tokio::test]
async fn an_agent_changes_no_hours_and_no_bill() {
    let w = World::new().await;
    let place = project(&w).await;
    price(&w, &place, "0", json!({"rate_cents":9000})).await;
    let spent = json!({"project":place,"start":ago(40),"end":ago(10)});
    let noted = save(&w, w.ada_agent, new(spent)).await;
    let paid = save(&w, w.ada, again(&noted, json!({"billable":true}))).await;
    w.trust(w.ada_agent, true).await;
    for change in [
        json!({"start":ago(40),"end":ago(0)}),
        json!({"end":ago(0)}),
        json!({"archived":true}),
        json!({"billable":false}),
        json!({"billable":true}),
        json!({"note":"x"}),
    ] {
        let input = again(&paid, change);
        assert_eq!(
            w.err(w.ada_agent, "time.save", input.clone()).await,
            Forbidden,
            "{input}"
        );
    }
    // A timer that a person finished is not shortened by one that an agent says ran since.
    let timer = save(&w, w.ada, new(json!({"start":ago(120)}))).await;
    save(&w, w.ada, again(&timer, json!({"end":ago(60)}))).await;
    let into = new(json!({"start":ago(90)}));
    assert_eq!(
        w.err(w.ada_agent, "time.save", into).await,
        InvalidTransition
    );
    let all = list(&w, w.ada, json!({})).await;
    assert_eq!(minutes(&all), 90);
    let cents: Vec<_> = all["sums"].as_array().unwrap().iter().collect();
    assert!(cents.iter().any(|s| s["cents"] == 4500), "{cents:?}");
}

/// Both ways to save it, and the pause of an agent. What ran when the day was settled may end, and it
/// is in no settled sum.
#[tokio::test]
async fn nothing_comes_into_a_settled_day() {
    let w = World::new().await;
    let running = save(&w, w.bob, new(json!({"start":ago(3 * 1440),"zone":"UTC"}))).await;
    let place = project(&w).await;
    let fields = json!({"title":"Build","project":place,"assignee":w.ada_agent.actor});
    let issue = w.issue_with(w.ada, fields).await;
    let go = json!({"id":issue["id"],"expected":"1","status":"in_progress"});
    w.ok(w.ada_agent, "issue.transition", go).await;
    let seat = id();
    let beat = |state: &str| json!({"session_id":seat,"state":state,"listener":true});
    w.ok(w.ada_agent, "session.beat", beat("working")).await;
    w.ok(w.ada_agent, "session.beat", beat("idle")).await;
    let until = (chrono::Utc::now() + chrono::Duration::days(1)).date_naive();
    let lock = id();
    let settle = |open: bool| json!({"lock":{"id":lock,"until":until,"archived":open}});
    w.ok(w.ada, "time.save", settle(false)).await;
    for input in [
        json!({"start":ago(2 * 1440)}),
        json!({"start":ago(2 * 1440),"end":ago(2 * 1440 - 60)}),
        json!({}),
    ] {
        let input = new(input);
        assert_eq!(
            w.err(w.bob, "time.save", input.clone()).await,
            InvalidTransition,
            "{input}"
        );
    }
    w.ok(w.ada_agent, "session.beat", beat("working")).await;
    // What the agent does now is a new entry, and it is late as soon as it ends.
    w.ok(w.ada_agent, "session.beat", beat("idle")).await;
    let work = list(&w, w.ada, json!({"agent":true})).await;
    let late: Vec<_> = work["items"].as_array().unwrap().iter().collect();
    let late: Vec<_> = late.iter().map(|e| e["late"] == true).collect();
    assert_eq!(late, [true, false], "the one before stays as it was");

    let stopped = save(
        &w,
        w.bob,
        again(&running, json!({"end":ago(3 * 1440 - 45)})),
    )
    .await;
    assert_eq!(
        (&stopped["late"], &stopped["locked"], &stopped["settled"]),
        (&json!(true), &json!(true), &json!(true))
    );
    let sums = list(&w, w.bob, json!({})).await["sums"].clone();
    assert_eq!(
        (&sums[0]["late"], &sums[0]["seconds"]),
        (&json!(true), &json!(45 * 60))
    );
    // Whoever settles these days again has seen it.
    w.ok(w.ada, "time.save", settle(true)).await;
    let open = list(&w, w.bob, json!({})).await;
    assert_eq!(open["items"][0]["late"], false);
}

/// The server alone says where one timer ends and the next one begins, also after an edit by hand.
#[tokio::test]
async fn an_edited_timer_still_ends_where_the_next_one_begins() {
    let w = World::new().await;
    let began = ago(1440);
    let m = |minutes: i64| began + chrono::Duration::minutes(minutes);
    let timer = async |from: i64, to: i64| {
        let one = save(&w, w.bob, new(json!({"start":m(from),"zone":"UTC"}))).await;
        save(&w, w.bob, again(&one, json!({"end":m(to)}))).await
    };
    let a = timer(0, 60).await;
    let b = timer(60, 120).await;
    let longer = save(&w, w.bob, again(&a, json!({"start":m(0),"end":m(90)}))).await;
    assert_eq!((at(&longer["end"]), &longer["cut"]), (m(60), &json!(true)));
    assert_eq!(minutes(&list(&w, w.bob, json!({})).await), 120);
    // The next one moves into it, and the first one gives way.
    save(&w, w.bob, again(&b, json!({"start":m(30),"end":m(120)}))).await;
    let ends = async || {
        let all = list(&w, w.bob, json!({})).await;
        let of = |n: usize| (at(&all["items"][n]["start"]), at(&all["items"][n]["end"]));
        [of(1), of(0)]
    };
    assert_eq!(ends().await, [(m(0), m(30)), (m(30), m(120))]);
    // One step back moves both.
    let events = w
        .ok(
            w.bob,
            "event.list",
            json!({"subject":format!("time_entry:{}", s(&b["id"]))}),
        )
        .await;
    w.undo(w.bob, &events["items"][0]).await.unwrap();
    assert_eq!(ends().await, [(m(0), m(60)), (m(60), m(120))]);
    // A timer that runs goes on when it began earlier, and still ends the one before.
    let runs = save(&w, w.bob, new(json!({"start":ago(20)}))).await;
    let earlier = save(&w, w.bob, again(&runs, json!({"start":ago(30)}))).await;
    assert_eq!((earlier.get("end"), &earlier["cut"]), (None, &json!(false)));
}

/// An admin brings the hours of somebody else, and is no admin any more.
#[tokio::test]
async fn a_former_admin_neither_reads_nor_takes_back_the_hours_of_others() {
    let w = World::new().await;
    let role = async |who: Principal, role: &str| {
        let sql = format!(
            "UPDATE actors SET role='{role}' WHERE workspace_id=$1 AND id='{}'",
            who.actor
        );
        w.sql(&sql).await;
    };
    role(w.bob, "admin").await;
    let row = |n: u32, who: Principal| {
        json!({"external_ref":format!("clockify:{n}"),"person":who.actor,"note":"Hers alone","billable":false,
            "start":"2026-11-10T09:00:00Z","end":"2026-11-10T10:00:00Z"})
    };
    let bring = |rows: Value| json!({"import":{"dry_run":false,"zone":"UTC","rows":rows}});
    w.ok(
        w.bob,
        "time.save",
        bring(json!([row(1, w.bob), row(2, w.ada)])),
    )
    .await;
    let event = w.last_event(w.bob, "time.save").await;
    role(w.bob, "member").await;
    let seen = snapshot(&w, w.bob, 100).await;
    let hers = list(&w, w.ada, json!({})).await["items"][0].clone();
    save(&w, w.ada, again(&hers, json!({"note":"Hers alone, still"}))).await;
    let then = delta(&w, w.bob, &seen).await.unwrap();
    for copy in [&seen, &then, &snapshot(&w, w.bob, 1).await] {
        let all = format!("{:?}", copy.rows);
        assert!(
            all.matches("Hers alone").count() == 1,
            "only his own: {all}"
        );
        assert!(!all.contains(s(&hers["id"])));
    }
    let count = "SELECT count(*) FROM time_entries WHERE workspace_id=$1 AND archived_at IS NULL";
    // Nothing of it was touched since, and still not all of it is his.
    w.sql("UPDATE time_entries e SET rev=i.rev FROM time_imports i WHERE e.workspace_id=$1 AND i.entry_id=e.id")
        .await;
    assert_eq!(w.undo(w.bob, &event).await, Err(Forbidden));
    assert_eq!(w.count(count).await, 2);
}

/// What somebody could not read stays with the issue it was written for.
#[tokio::test]
async fn a_hidden_note_does_not_leave_its_issue() {
    let w = World::new().await;
    let fields = json!({"title":"Secret plan","scope":"private"});
    let hidden = w.issue_with(w.ada, fields).await;
    let open = w.issue(w.ada, "Open").await;
    let row = json!({"external_ref":"clockify:1","person":w.bob.actor,"issue":hidden["id"],"note":"Secret plan",
        "start":"2026-11-10T09:00:00Z","end":"2026-11-10T10:00:00Z","billable":false});
    let bring = json!({"import":{"dry_run":false,"zone":"UTC","rows":[row]}});
    w.ok(w.ada, "time.save", bring).await;
    let his = list(&w, w.bob, json!({})).await["items"][0].clone();
    assert_eq!((his.get("issue"), his.get("note")), (None, None));
    for to in [json!({"issue":open["id"]}), json!({"issue":null})] {
        assert_eq!(
            w.err(w.bob, "time.save", again(&his, to)).await,
            InvalidInput
        );
    }
    // With words of his own the rest of it is his to change.
    let said = save(&w, w.bob, again(&his, json!({"billable":true}))).await;
    assert_eq!((said.get("issue"), said.get("note")), (None, None));
    let all = format!("{:?}", snapshot(&w, w.bob, 100).await.rows);
    assert!(!all.contains("Secret plan"));
}

/// Half a copy may still hold a row that belongs to somebody else since.
#[tokio::test]
async fn a_copy_in_pages_ends_when_hours_change_their_person() {
    let w = World::new().await;
    let row = |who: Principal| {
        json!({"external_ref":"clockify:1","person":who.actor,"billable":false,
            "start":"2026-11-10T09:00:00Z","end":"2026-11-10T10:00:00Z"})
    };
    let bring = |who: Principal| json!({"import":{"dry_run":false,"zone":"UTC","rows":[row(who)]}});
    w.ok(w.ada, "time.save", bring(w.bob)).await;
    let first = async |cursor: Option<String>| {
        let (zero, one) = (Seq::ZERO, Some(1));
        sync::sync_page(&w.core.pool, w.bob, zero, None, one, cursor.as_deref()).await
    };
    let page = first(None).await.unwrap();
    w.ok(w.ada, "time.save", bring(w.ada)).await;
    assert_eq!(first(page.cursor).await.err(), Some(CursorExpired));
    assert_eq!(list(&w, w.bob, json!({})).await["total_count"], 0);
    let page = first(None).await.unwrap();
    let event = w.last_event(w.ada, "time.save").await;
    w.undo(w.ada, &event).await.unwrap();
    assert_eq!(first(page.cursor).await.err(), Some(CursorExpired));
    assert_eq!(list(&w, w.bob, json!({})).await["total_count"], 1);
}

/// Why a week came back is between the person and an admin.
#[tokio::test]
async fn an_agent_without_the_grant_reads_no_reason() {
    let w = World::new().await;
    let week = |state: &str| json!({"lock":{"id":w.ws,"person":w.bob.actor,"from":"2026-11-09","until":"2026-11-15","state":state}});
    w.ok(w.bob, "time.save", week("handed_in")).await;
    let mut back = week("returned");
    back["lock"]["note"] = json!("Your doctor");
    w.ok(w.ada, "time.save", back).await;
    for grant in [false, true] {
        w.trust(w.bob_agent, grant).await;
        let told = list(&w, w.bob_agent, json!({})).await.to_string();
        let copy = format!("{:?}", snapshot(&w, w.bob_agent, 100).await.rows);
        assert_eq!(told.contains("Your doctor"), grant);
        assert_eq!(copy.contains("Your doctor"), grant);
    }
}

/// What an hour cost when it was saved, in the currency of then. No rate is an answer as well.
#[tokio::test]
async fn hours_keep_the_price_they_were_saved_with() {
    let w = World::new().await;
    let place = project(&w).await;
    price(&w, &place, "0", json!({})).await;
    let spent = |from: i64, to: i64| json!({"project":place,"start":ago(from),"end":ago(to)});
    let free = save(&w, w.ada, new(spent(300, 240))).await;
    price(&w, &place, "1", json!({"rate_cents":9000})).await;
    let euro = save(&w, w.ada, new(spent(240, 180))).await;
    let dollar = json!({"rate_cents":10000,"currency":"USD"});
    price(&w, &place, "2", dollar).await;
    save(&w, w.ada, new(spent(180, 120))).await;
    // Another word does not change what it costs.
    for old in [&free, &euro] {
        let same = save(&w, w.ada, again(old, json!({"note":"x"}))).await;
        assert_eq!(
            (same.get("rate_cents"), same.get("currency")),
            (old.get("rate_cents"), old.get("currency"))
        );
    }
    let row = json!({"external_ref":"clockify:usd","start":ago(120),"end":ago(60),"billable":true,
        "rate_cents":7000,"currency":"USD"});
    let bring = json!({"import":{"dry_run":false,"zone":"UTC","rows":[row]}});
    w.ok(w.ada, "time.save", bring).await;
    let all = list(&w, w.ada, json!({})).await;
    let mut sums: Vec<_> = all["sums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["currency"].as_str(), s["cents"].as_u64()))
        .collect();
    sums.sort();
    assert_eq!(
        sums,
        [
            (None, None),
            (Some("EUR"), Some(9000)),
            (Some("USD"), Some(7000)),
            (Some("USD"), Some(10000))
        ]
    );
    // It moves away and comes back at the price it had.
    let other = customer(&w, w.ada).await.0;
    price(&w, &other, "0", json!({"rate_cents":1000})).await;
    let known = list(&w, w.ada, json!({"to":euro["day"]})).await["items"].clone();
    let known = known
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == euro["id"]);
    let there = save(&w, w.ada, again(known.unwrap(), json!({"project":other}))).await;
    assert_eq!(there["rate_cents"], 1000);
    let event = w.last_event(w.ada, "time.save").await;
    w.undo(w.ada, &event).await.unwrap();
    let all = list(&w, w.ada, json!({"project":place})).await;
    let back = all["items"].as_array().unwrap().iter();
    let back = back.clone().find(|e| e["id"] == euro["id"]).unwrap();
    assert_eq!(
        (&back["rate_cents"], &back["currency"]),
        (&json!(9000), &json!("EUR"))
    );
}

/// Taking back a switch takes back both halves: the new timer is gone, the old one goes on.
#[tokio::test]
async fn a_switch_is_taken_back_whole() {
    let w = World::new().await;
    let first = save(&w, w.bob, new(json!({"start":ago(60)}))).await;
    let second = save(&w, w.bob, new(json!({"start":ago(10)}))).await;
    let events = w
        .ok(
            w.bob,
            "event.list",
            json!({"subject":format!("time_entry:{}", s(&second["id"]))}),
        )
        .await;
    w.undo(w.bob, &events["items"][0]).await.unwrap();
    let on = list(&w, w.bob, json!({})).await;
    assert_eq!(
        (
            &on["total_count"],
            &on["items"][0]["id"],
            on["items"][0].get("end")
        ),
        (&json!(1), &first["id"], None)
    );
    assert_eq!(on["items"][0]["cut"], false);
}

/// One hour has a name in the other program and one in its table. A correction finds it by either.
#[tokio::test]
async fn an_hour_keeps_both_of_its_names() {
    let w = World::new().await;
    let hour = |h: u32, m: u32| format!("2026-11-10T{h:02}:{m:02}:00Z");
    let row = |name: &str, end: String| json!({"external_ref":name,"start":hour(9, 0),"end":end,"billable":false});
    let bring = async |row: Value| {
        let input = json!({"import":{"dry_run":false,"zone":"UTC","rows":[row]}});
        w.ok(w.ada, "time.save", input).await["import"].clone()
    };
    let steps = [
        row("clockify:x", hour(10, 0)),
        row("clockify-csv:a", hour(10, 0)),
        row("clockify:x", hour(10, 30)),
        row("clockify:x", hour(10, 30)),
        row("clockify:x", hour(10, 30)),
    ];
    let mut last = json!(null);
    for step in steps {
        last = bring(step).await;
    }
    assert_eq!(last["unchanged"], 1);
    let all = list(&w, w.ada, json!({})).await;
    assert_eq!((&all["total_count"], minutes(&all)), (&json!(1), 90));
}

/// A file says what the clock on the wall showed and who was where. The server alone turns that into
/// a moment, so it does not matter which computer read the file.
#[tokio::test]
async fn an_import_is_counted_first_and_taken_back_whole() {
    let w = World::new().await;
    let row = |name: &str, day: u32, note: &str| {
        json!({"external_ref":format!("clockify:{name}"),"note":note,"billable":false,
            "start":format!("2026-11-{day:02}T09:00:00Z"),"end":format!("2026-11-{day:02}T10:00:00Z")})
    };
    let bring = |dry: bool, rows: Value| json!({"import":{"dry_run":dry,"zone":"Europe/Berlin","clock":true,"rows":rows}});
    let done = |v: Value| {
        ["created", "updated", "unchanged", "locked"].map(|k| v["import"][k].as_u64().unwrap())
    };
    let old = json!([row("old", 9, "Before"), row("shut", 2, "Before")]);
    w.ok(w.ada, "time.save", bring(false, old)).await;
    let settle = json!({"lock":{"id":id(),"until":"2026-11-05"}});
    w.ok(w.ada, "time.save", settle).await;
    save(&w, w.ada, new(json!({"start":ago(60),"end":ago(30)}))).await;
    let rows = json!([
        row("old", 9, "After"),
        row("shut", 2, "After"),
        row("new", 10, "After")
    ]);
    let events = "SELECT count(*) FROM audit_events WHERE workspace_id=$1";
    let before = w.count(events).await;
    let dry = w.ok(w.ada, "time.save", bring(true, rows.clone())).await;
    assert_eq!(done(dry), [1, 1, 0, 1]);
    assert_eq!(w.count(events).await, before, "a preview is no history");
    let copy = snapshot(&w, w.ada, 100).await;
    let real = w.ok(w.ada, "time.save", bring(false, rows.clone())).await;
    assert_eq!(done(real), [1, 1, 0, 1]);
    let event = w.last_event(w.ada, "time.save").await;
    let again = w.ok(w.ada, "time.save", bring(false, rows.clone())).await;
    assert_eq!(done(again), [0, 0, 2, 1]);
    let all = list(&w, w.ada, json!({"to":"2026-11-30"})).await;
    let new = &all["items"][0];
    assert_eq!(
        (&new["start"], &new["day"], &new["offset"]),
        (
            &json!("2026-11-10T08:00:00Z"),
            &json!("2026-11-10"),
            &json!(60)
        )
    );
    w.undo(w.ada, &event).await.unwrap();
    let all = list(&w, w.ada, json!({"to":"2026-11-30"})).await;
    assert_eq!(all["total_count"], 2);
    assert_eq!(all["items"][0]["note"], "Before");
    // The copy that followed knows the same as a new one, and the file can come again.
    let followed = delta(&w, w.ada, &copy).await.unwrap();
    assert_eq!(followed.rows, snapshot(&w, w.ada, 100).await.rows);
    let once_more = w.ok(w.ada, "time.save", bring(false, rows)).await;
    assert_eq!(done(once_more), [1, 1, 0, 1]);
}

/// At the end of summer time a clock shows two to three twice. The length says which one it was, and
/// without one nobody guesses.
#[tokio::test]
async fn the_hour_that_comes_twice_is_told_by_its_length() {
    let w = World::new().await;
    let row = |name: &str, from: &str, to: &str, seconds: Option<u32>| {
        let mut row = json!({"external_ref":format!("clockify-csv:{name}"),"billable":false,
            "start":format!("2026-10-25T{from}:00Z"),"end":format!("2026-10-25T{to}:00Z")});
        if let Some(seconds) = seconds {
            row["seconds"] = json!(seconds);
        }
        row
    };
    let bring = |clock: bool, rows: Value| json!({"import":{"dry_run":false,"zone":"Europe/Berlin","clock":clock,"rows":rows}});
    let rows = json!([
        row("hour", "02:30", "02:30", Some(3600)),
        row("half", "02:45", "02:15", Some(1800)),
        row("none", "02:10", "02:20", None),
        row("day", "01:00", "04:00", Some(4 * 3600)),
    ]);
    let done = w.ok(w.ada, "time.save", bring(true, rows)).await["import"].clone();
    assert_eq!((&done["created"], &done["unclear"]), (&json!(3), &json!(1)));
    let all = list(&w, w.ada, json!({})).await;
    assert_eq!(minutes(&all), 60 + 30 + 240);
    // The same hours with a key are the same entries.
    let exact = |name: &str, from: &str, to: &str| {
        json!({"external_ref":format!("clockify:{name}"),"billable":false,
            "start":format!("2026-10-25T{from}:00Z"),"end":format!("2026-10-25T{to}:00Z")})
    };
    let rows = json!([
        exact("hour", "00:30", "01:30"),
        exact("half", "00:45", "01:15")
    ]);
    let done = w.ok(w.ada, "time.save", bring(false, rows)).await["import"].clone();
    assert_eq!((&done["created"], &done["updated"]), (&json!(0), &json!(2)));
}

/// Both of the hours that come twice can have the same length. Only the entry with an ID says which.
#[tokio::test]
async fn a_tie_in_the_hour_that_comes_twice_is_never_an_entry_of_its_own() {
    let bring = |clock: bool, row: Value| json!({"import":{"dry_run":false,"zone":"Europe/Berlin","clock":clock,"rows":[row]}});
    let table = bring(
        true,
        json!({"external_ref":"clockify-csv:half","billable":false,"seconds":1800,
            "start":"2026-10-25T02:10:00Z","end":"2026-10-25T02:40:00Z"}),
    );
    // The second time.
    let exact = bring(
        false,
        json!({"external_ref":"clockify:half","billable":false,
            "start":"2026-10-25T01:10:00Z","end":"2026-10-25T01:40:00Z"}),
    );
    for table_first in [true, false] {
        let w = World::new().await;
        let import = async |input: &Value| {
            let done = w.ok(w.ada, "time.save", input.clone()).await["import"].clone();
            ["created", "updated", "unchanged", "unclear"].map(|k| done[k].as_u64().unwrap())
        };
        if table_first {
            assert_eq!(import(&table).await, [0, 0, 0, 1]);
        }
        assert_eq!(import(&exact).await, [1, 0, 0, 0]);
        assert_eq!(import(&table).await, [0, 1, 0, 0]);
        // The same file again finds the same entry.
        assert_eq!(import(&table).await, [0, 0, 1, 0]);
        let all = list(&w, w.ada, json!({})).await;
        assert_eq!(
            (minutes(&all), all["items"].as_array().unwrap().len()),
            (30, 1)
        );
    }
}

/// A person says that a week is done, an admin settles it or gives it back with a reason.
#[tokio::test]
async fn a_week_is_handed_in_and_settled() {
    let w = World::new().await;
    // A Monday, and an hour on its Wednesday.
    let (from, until) = ("2026-11-09", "2026-11-15");
    let hour = |h: u32| format!("2026-11-11T{h:02}:00:00Z");
    let spent = json!({"start":hour(9),"end":hour(10),"zone":"UTC"});
    let entry = save(&w, w.bob, new(spent)).await;
    let week = |of: &str, who: Principal, state: &str| json!({"lock":{"id":of,"person":who.actor,"from":from,"until":until,"state":state}});
    let mut copies = vec![];
    for who in [w.ada, w.bob, w.bob_agent] {
        copies.push((who, snapshot(&w, who, 100).await));
    }
    let (one, two) = (id(), id());
    // Nobody hands in the week of another person, no agent does it, and no person settles their own.
    for (who, input) in [
        (w.ada, week(&one, w.bob, "handed_in")),
        (w.bob, week(&one, w.ada, "handed_in")),
        (w.bob_agent, week(&one, w.bob, "handed_in")),
        (w.bob, week(&one, w.bob, "settled")),
        (w.bob, week(&one, w.bob, "returned")),
    ] {
        assert_eq!(
            w.err(who, "time.save", input.clone()).await,
            Forbidden,
            "{input}"
        );
    }
    let mut odd = week(&one, w.bob, "handed_in");
    odd["lock"]["until"] = json!("2026-11-16");
    assert_eq!(w.err(w.bob, "time.save", odd).await, InvalidInput);

    w.ok(w.bob, "time.save", week(&one, w.bob, "handed_in"))
        .await;
    let shut = async || {
        let all = list(&w, w.bob, json!({"from":from,"to":until})).await;
        let e = &all["items"][0];
        [e["locked"] == true, e["settled"] == true]
    };
    assert_eq!(shut().await, [true, false]);
    let now = list(&w, w.bob, json!({})).await["items"][0].clone();
    let touch = again(&now, json!({"note":"x"}));
    assert_eq!(
        w.err(w.bob, "time.save", touch.clone()).await,
        InvalidTransition
    );
    // It comes back with a reason, and it is open.
    let mut back = week(&one, w.bob, "returned");
    back["lock"]["note"] = json!("Tuesday is missing");
    w.ok(w.ada, "time.save", back).await;
    assert_eq!(shut().await, [false, false]);
    let told = list(&w, w.bob, json!({})).await["locks"].clone();
    assert_eq!(
        (&told[0]["state"], &told[0]["note"]),
        (&json!("returned"), &json!("Tuesday is missing"))
    );
    let now = list(&w, w.bob, json!({})).await["items"][0].clone();
    save(&w, w.bob, again(&now, json!({"note":"x"}))).await;
    // The next try is another one. Whoever still looks at the first settles nothing.
    w.ok(w.bob, "time.save", week(&two, w.bob, "handed_in"))
        .await;
    assert_eq!(
        w.err(w.ada, "time.save", week(&one, w.bob, "settled"))
            .await,
        InvalidTransition
    );
    w.ok(w.ada, "time.save", week(&two, w.bob, "settled")).await;
    assert_eq!(shut().await, [true, true]);
    let mut gone = week(&two, w.bob, "handed_in");
    gone["lock"]["archived"] = json!(true);
    assert_eq!(w.err(w.bob, "time.save", gone).await, InvalidTransition);
    // Nobody loaded anything anew for it, and every copy knows what a new one knows.
    for (who, copy) in copies {
        let followed = delta(&w, who, &copy).await.unwrap();
        assert_eq!(followed.rows, snapshot(&w, who, 100).await.rows);
    }
    let hers = snapshot(&w, w.ada_agent, 100).await;
    assert!(!format!("{:?}", hers.rows).contains(&two));
    assert_eq!(s(&entry["id"]), s(&now["id"]));
    // A week in which a timer runs is not done.
    let monday = zack_proto::phrase::monday(chrono::Utc::now().date_naive());
    save(&w, w.bob, new(json!({}))).await;
    let mut this = week(&id(), w.bob, "handed_in");
    this["lock"]["from"] = json!(monday);
    this["lock"]["until"] = json!(monday + chrono::Days::new(6));
    assert_eq!(w.err(w.bob, "time.save", this).await, InvalidTransition);
}
