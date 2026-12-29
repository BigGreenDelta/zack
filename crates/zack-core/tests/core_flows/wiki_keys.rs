use super::*;

#[tokio::test]
async fn renaming_project_keys_keeps_direct_wiki_edits_and_replicas_private() {
    let w = World::new().await;
    let agent = w.ada_agent;
    let a = id();
    let project = |rev: &str, prefix: Option<&str>| {
        let mut v = json!({"id":a,"expected":rev,"name":"App","slug":"app",
            "tier":"firma","health":"unknown","archived":false});
        if let Some(p) = prefix {
            v["prefix"] = json!(p);
        }
        v
    };
    w.ok(w.ada, "project.save", project("0", None)).await;
    w.trust(agent, true).await;
    let open = w
        .issue_with(
            w.ada,
            json!({"title":"Open one","project":a,"assignee":agent.actor,
        "planned_on":"2000-01-01"}),
        )
        .await;
    let hidden = w
        .issue_with(
            w.ada,
            json!({"title":"Hidden one","project":a,"scope":"private",
        "assignee":agent.actor,"due_on":"2000-01-01"}),
        )
        .await;
    let hid = s(&hidden["id"]).to_owned();
    w.policy(agent, json!({"pages":true})).await;
    let page = |pid: &str, rev: &str, slug: &str, scope: &str, text: &str| {
        json!({"id":pid,"expected":rev,
        "title":slug,"slug":slug,"purpose":"knowledge","scope":scope,"markdown":text})
    };
    let (shared, private) = (id(), id());
    let text = "[[APP-1]] [[APP-2]] [[NEW-1]] [[NEW-2]]";
    // Written directly by the agent, before the project has any prefix.
    let r = w
        .ok(
            agent,
            "page.save",
            page(&shared, "0", "shared", "workspace", text),
        )
        .await;
    assert_eq!(r["type"], "page", "{r}");
    let r = w
        .ok(
            agent,
            "page.save",
            page(&private, "0", "secret", "private", text),
        )
        .await;
    assert_eq!(r["type"], "page", "{r}");
    let people = [w.ada, w.bob, agent, w.bob_agent];
    let (iopen, ihid) = (format!("issue:{}", s(&open["id"])), format!("issue:{hid}"));
    for (rev, prefix) in [
        ("1", Some("APP")),
        ("2", Some("NEW")),
        ("3", None),
        ("4", Some("APP")),
    ] {
        let mut old = vec![];
        for who in people {
            old.push(snapshot(&w, who, 100).await);
        }
        w.ok(w.ada, "project.save", project(rev, prefix)).await;
        for (who, old) in people.into_iter().zip(&old) {
            let new = delta(&w, who, old).await.unwrap();
            let full = snapshot(&w, who, 100).await;
            assert_eq!(new.rows, full.rows, "{prefix:?}");
            let sees = who.actor == w.ada.actor || who.actor == agent.actor;
            let dump = format!("{:?}", full.rows);
            assert_eq!(dump.contains(&hid), sees, "{prefix:?} hidden issue");
            assert_eq!(dump.contains(&private), sees, "{prefix:?} private page");
            let got = w.ok(who, "page.get", json!({"ref":"wiki:shared"})).await;
            let want = if sees {
                json!([iopen, ihid])
            } else {
                json!([iopen])
            };
            assert_eq!(got["links"], want, "{prefix:?}");
        }
        let today = w.ok(agent, "issue.today", json!({})).await;
        assert_eq!(today["total_count"], 2);
        let next = w.ok(agent, "issue.next", json!({})).await;
        let key = |v: &Value| v["key"].as_str().map(str::to_owned);
        assert_eq!(key(&today["items"][0]), prefix.map(|p| format!("{p}-2")));
        assert_eq!(key(&today["items"][1]), prefix.map(|p| format!("{p}-1")));
        assert_eq!(key(&next["issue"]), prefix.map(|p| format!("{p}-2")));
    }
    // The same agent without the private grant: the switch must not reveal the hidden issue.
    w.trust(agent, false).await;
    let r = w
        .ok(
            agent,
            "page.save",
            page(&shared, "1", "shared", "workspace", "[[APP-2]] [[APP-1]] x"),
        )
        .await;
    assert_eq!(r["type"], "page");
    assert_eq!(r["value"]["links"], json!([iopen]));
    assert!(!r.to_string().contains(&hid));
    assert_eq!(
        w.err(
            agent,
            "page.save",
            page(&private, "1", "secret", "private", "y")
        )
        .await,
        NotFound
    );
    let today = w.ok(agent, "issue.today", json!({})).await;
    assert_eq!(today["total_count"], 1);
    assert_eq!(today["items"][0]["key"], "APP-1");
    assert_eq!(
        w.ok(agent, "issue.next", json!({})).await["issue"]["key"],
        "APP-1"
    );
    // Evidence by a hidden key looks like evidence by an unknown key.
    for key in ["APP-2", "APP-99"] {
        let mut p = page(&shared, "2", "shared", "workspace", "z");
        p["evidence"] = json!({"source_ref":key,"note":"n"});
        assert_eq!(w.err(agent, "page.save", p).await, NotFound);
    }
    // Pausing the agent stops direct edits. It can still read open issues.
    let r = w.ok(w.bob_agent, "issue.today", json!({})).await;
    assert_eq!(r["total_count"], 0);
    w.policy(agent, json!({"pages":true,"commit":false})).await;
    let mut p = page(&shared, "2", "shared", "workspace", "z");
    p["evidence"] = json!({"source_ref":"APP-1","note":"n"});
    let r = w.ok(agent, "page.save", p).await;
    assert_eq!(r["type"], "proposal", "{r}");
    assert_eq!(
        w.ok(agent, "issue.next", json!({})).await["issue"]["key"],
        "APP-1"
    );
}
