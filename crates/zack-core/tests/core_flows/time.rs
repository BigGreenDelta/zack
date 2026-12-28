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
    // The zone is known from now on, and a clock that is ahead costs nobody an hour.
    let second = save(&w, w.bob, new(json!({"note":"Mail","start":ago(-5)}))).await;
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
            "start":"2026-11-10T09:00:00Z","end":"2026-11-10T10:00:00Z","billable":true,"rate_cents":5000})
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
    assert_eq!((first.projects.created, first.settled.created), (1, 2));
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
