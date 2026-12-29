//! The order that people set by hand, filters with several values, and what a saved view keeps.
use super::*;

impl World {
    /// Titles page by page, so the cursor has to know the order as well.
    async fn titles(&self, who: Principal, filter: Value) -> Vec<String> {
        let mut out = vec![];
        let mut input = json!({"filter": filter, "limit": 2});
        loop {
            let page = self.ok(who, "issue.list", input.clone()).await;
            for i in page["items"].as_array().unwrap() {
                out.push(s(&i["title"]).to_owned());
            }
            if page["cursor"].is_null() {
                return out;
            }
            input["cursor"] = page["cursor"].clone();
        }
    }
}

#[tokio::test]
async fn people_order_issues_by_hand_and_agents_do_not() {
    let w = World::new().await;
    let mut all = vec![];
    for title in ["A", "B", "C", "D", "E"] {
        all.push(w.issue(w.ada, title).await);
    }
    assert_eq!(w.titles(w.ada, json!({})).await, ["A", "B", "C", "D", "E"]);
    // Nobody moved the others, so their numbers are their places.
    w.patch(w.ada, &all[3], json!({"position": 1.5})).await;
    assert_eq!(w.titles(w.ada, json!({})).await, ["A", "D", "B", "C", "E"]);
    w.patch(w.ada, &all[0], json!({"position": 1e6})).await;
    assert_eq!(w.titles(w.ada, json!({})).await, ["D", "B", "C", "E", "A"]);
    let read = w.get(w.ada, &ready::of(&all[3])).await;
    assert_eq!(read["position"], 1.5);
    // Priority still comes first.
    w.patch(w.ada, &all[4], json!({"priority": "urgent"})).await;
    assert_eq!(w.titles(w.ada, json!({})).await, ["E", "D", "B", "C", "A"]);

    let input = json!({"id":all[1]["id"],"expected":w.rev(&all[1]).await,"patch":{"position":0.1}});
    assert_eq!(w.err(w.ada_agent, "issue.update", input).await, Forbidden);
}

#[tokio::test]
async fn a_filter_takes_several_people_and_days() {
    let w = World::new().await;
    let today = chrono::Utc::now().date_naive();
    let day = |n: i64| (today + chrono::Duration::days(n)).to_string();
    for (title, who, due) in [
        ("Late", w.ada, Some(day(-3))),
        ("Soon", w.bob, Some(day(2))),
        ("Far", w.ada, Some(day(30))),
        ("Never", w.bob, None),
    ] {
        let mut fields = json!({"title": title, "assignee": who.actor});
        if let Some(due) = due {
            fields["due_on"] = json!(due);
        }
        w.issue_with(w.ada, fields).await;
    }
    w.issue(w.ada, "Nobody").await;
    let two = json!({"assignees": [w.ada.actor, w.bob.actor]});
    assert_eq!(w.titles(w.ada, two).await.len(), 4);
    assert_eq!(w.titles(w.ada, json!({"due": "overdue"})).await, ["Late"]);
    assert_eq!(w.titles(w.ada, json!({"due": "week"})).await, ["Soon"]);
    let both = json!({"due": "week", "assignees": [w.ada.actor]});
    assert!(w.titles(w.ada, both).await.is_empty());
}

#[tokio::test]
async fn a_view_keeps_its_picture_and_its_look_until_it_is_put_away() {
    let w = World::new().await;
    let id = id();
    let look = json!({"group":"project","lanes":"assignee","sort":"manual","hidden":["status:done"],"children":true});
    let save = |expected: &str, more: Value| {
        let mut v = json!({"id":id,"expected":expected,"name":"Mine","filter":{},"layout":"board","visibility":"workspace"});
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let made = save("0", json!({"icon":"bolt","display":look}));
    let made = w.ok(w.ada, "view.save", made).await;
    assert_eq!((&made["icon"], &made["display"]), (&json!("bolt"), &look));
    // A save is the whole view, and anybody may tune a shared one.
    let plain = w.ok(w.bob, "view.save", save("1", json!({}))).await;
    assert!(plain.get("icon").is_none() && plain.get("display").is_none());
    assert_eq!(
        w.err(w.ada, "view.save", save("2", json!({"icon": ""})))
            .await,
        InvalidInput
    );
    let gone = save("2", json!({"archived": true}));
    assert_eq!(
        w.err(w.ada_agent, "view.save", gone.clone()).await,
        Forbidden
    );
    w.issue(w.ada, "Seen").await;
    let list = json!({"view": id});
    for who in [w.ada, w.bob] {
        let seen = w.ok(who, "issue.list", list.clone()).await;
        assert_eq!(seen["items"].as_array().unwrap().len(), 1);
    }
    assert_eq!(w.ok(w.ada, "view.save", gone).await["archived"], true);
    for who in [w.ada, w.bob] {
        assert_eq!(w.err(who, "issue.list", list.clone()).await, NotFound);
    }
    let back = w.ok(w.ada, "view.save", save("3", json!({}))).await;
    assert!(back.get("archived").is_none());
    let seen = w.ok(w.bob, "issue.list", list).await;
    assert_eq!(seen["items"].as_array().unwrap().len(), 1);
}
