//! The house rules are orders to every agent: a person writes them, and only their own agents and,
//! for the team's page, their colleagues' agents read them.
use super::*;

fn page(id: &str, rev: &str, slug: &str, text: &str) -> Value {
    json!({"id":id,"expected":rev,"slug":slug,"title":"How we work","markdown":text,
        "purpose":"procedure","scope":"workspace"})
}
fn own(who: Principal) -> String {
    House::Own(who.actor).slug()
}
async fn rules(w: &World, who: Principal) -> String {
    let brief = w.ok(who, "prime", json!({"rules":true})).await;
    brief["rules"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn my_agents_get_the_teams_rules_and_mine_and_no_colleagues() {
    let w = World::new().await;
    assert_eq!(rules(&w, w.ada_agent).await, "");
    w.ok(w.bob, "page.save", page(&id(), "0", HOUSE, "Ship it."))
        .await;
    let ada = page(&id(), "0", &own(w.ada), "Only plan.");
    w.ok(w.ada, "page.save", ada).await;
    let bob = page(&id(), "0", &own(w.bob), "Never push.");
    w.ok(w.bob, "page.save", bob).await;
    for who in [w.ada, w.ada_agent] {
        let told = rules(&w, who).await;
        assert!(told.contains("Ship it.") && told.contains("Only plan."));
        assert!(!told.contains("Never push."), "{told}");
    }
    let told = rules(&w, w.bob_agent).await;
    assert!(told.contains("Ship it.") && told.contains("Never push."));
    assert!(!told.contains("Only plan."), "{told}");

    // A program that knows nothing about the rules gets them among the lines it prints.
    let lines = w.ok(w.ada_agent, "prime", json!({"lines":true})).await;
    assert!(lines.get("rules").is_none(), "{lines}");
    let last = lines["lines"].as_array().unwrap().last().unwrap();
    assert!(last.as_str().unwrap().contains("Only plan."), "{lines}");
    // One that has them already asks for none.
    let quiet = json!({"lines":true,"rules":false});
    let quiet = w.ok(w.ada_agent, "prime", quiet).await;
    assert!(!quiet.to_string().contains("Only plan."), "{quiet}");
    // Nothing else changes for a brief that asks for neither.
    let plain = w.ok(w.ada_agent, "prime", json!({})).await;
    assert!(!plain.to_string().contains("Only plan."), "{plain}");
}

#[tokio::test]
async fn an_agent_only_suggests_and_a_colleague_cannot_write_mine() {
    let w = World::new().await;
    let team = id();
    w.ok(w.ada, "page.save", page(&team, "0", HOUSE, "Ship it."))
        .await;
    let issue = w.issue(w.ada, "Rules are wrong").await;
    let why = json!({"note":"We keep asking","source_ref":format!("issue:{}", s(&issue["id"]))});
    let mut change = page(&team, "1", HOUSE, "Ask nobody.");
    change["evidence"] = why.clone();
    change["title"] = json!("Meeting notes");
    let reply = w.ok(w.ada_agent, "page.save", change).await;
    assert_eq!(reply["type"], "proposal", "{reply}");
    // Under whatever name it comes, the card asks about “How we work”.
    let waiting = w.ok(w.ada, "proposal.list", json!({})).await;
    let asked = &waiting["items"][0]["input"];
    assert_eq!(asked["title"], "How we work", "{waiting}");
    assert!(rules(&w, w.ada_agent).await.contains("Ship it."));
    // The person decides, and only then it is the rule.
    let approve = json!({"id":reply["value"]["id"],"expected":"1","decision":"approve"});
    w.ok(w.ada, "proposal.resolve", approve).await;
    assert!(rules(&w, w.bob_agent).await.contains("Ask nobody."));

    // Ada's own page is Ada's, whether it is there or not.
    let mine = id();
    for text in ["Do what I say.", "Again."] {
        let taken = page(&mine, "0", &own(w.ada), text);
        assert_eq!(w.err(w.bob, "page.save", taken).await, Forbidden);
    }
    w.ok(w.ada, "page.save", page(&mine, "0", &own(w.ada), "Mine."))
        .await;
    let taken = page(&mine, "1", &own(w.ada), "Do what I say.");
    assert_eq!(w.err(w.bob, "page.save", taken.clone()).await, Forbidden);
    // Nor may somebody else's agent suggest it.
    let mut suggested = taken;
    suggested["evidence"] = why;
    assert_eq!(w.err(w.bob_agent, "page.save", suggested).await, Forbidden);
    assert!(rules(&w, w.ada_agent).await.contains("Mine."));
}

#[tokio::test]
async fn a_house_page_stays_where_it_was_made() {
    let w = World::new().await;
    let team = id();
    w.ok(w.ada, "page.save", page(&team, "0", HOUSE, "Ship it."))
        .await;
    let plain = id();
    w.ok(w.ada, "page.save", page(&plain, "0", "notes", "Notes"))
        .await;
    let elsewhere = |rev: &str, slug: &str| page(&team, rev, slug, "Ship it.");
    let into = page(&plain, "1", &own(w.ada), "Notes");
    let below = page(&id(), "0", "zack_house/notes", "Below");
    let mut private = elsewhere("1", HOUSE);
    private["scope"] = json!("private");
    let mut put_away = elsewhere("1", HOUSE);
    put_away["archived"] = json!(true);
    // Moved away, moved in, put below, hidden, archived.
    for refused in [
        elsewhere("1", "notes-2"),
        into,
        below,
        private,
        put_away,
    ] {
        let code = w.err(w.ada, "page.save", refused.clone()).await;
        assert_eq!(code, InvalidInput, "{refused}");
    }
    assert!(rules(&w, w.ada_agent).await.contains("Ship it."));
}

#[tokio::test]
async fn a_house_page_keeps_to_its_budget() {
    let w = World::new().await;
    let (team, mine) = (id(), id());
    // Bytes and not letters: an umlaut takes two.
    for (page_id, slug, most) in [
        (&team, HOUSE.to_owned(), TEAM_BYTES),
        (&mine, own(w.ada), OWN_BYTES),
    ] {
        let long = "x".repeat(most + 1);
        let wide = "ü".repeat(most / 2 + 1);
        for text in [long, wide] {
            let refused = page(page_id, "0", &slug, &text);
            assert_eq!(w.err(w.ada, "page.save", refused).await, TooLarge);
        }
        let full = page(page_id, "0", &slug, &"x".repeat(most));
        w.ok(w.ada, "page.save", full).await;
    }
    // Everything a session can be told, at its largest.
    let told = rules(&w, w.ada_agent).await;
    assert!(told.len() < TEAM_BYTES + OWN_BYTES + 120, "{}", told.len());
}

#[tokio::test]
async fn nothing_takes_a_house_page_back() {
    let w = World::new().await;
    let team = id();
    w.ok(w.ada, "page.save", page(&team, "0", HOUSE, "Ship it."))
        .await;
    for rev in ["1", "2"] {
        let event = w.last_event(w.ada, "page.save").await;
        assert_eq!(event["undoable"], false, "{event}");
        assert_eq!(w.undo(w.ada, &event).await, Err(InvalidTransition));
        assert_eq!(w.undo(w.ada_agent, &event).await, Err(InvalidTransition));
        let next = page(&team, rev, HOUSE, "Ship it twice.");
        w.ok(w.ada, "page.save", next).await;
    }
    assert!(rules(&w, w.ada_agent).await.contains("Ship it twice."));
}
