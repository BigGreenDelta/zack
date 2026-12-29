use super::*;

#[tokio::test]
async fn only_the_sentence_is_published_from_a_saved_chat() {
    let w = World::new().await;
    let agent = w.ada_agent;
    let limited = w.connect(agent.actor).await;
    w.trust(agent, true).await;
    w.trust(w.bob_agent, true).await;
    let (shared, private, other) = (id(), id(), id());
    w.page(w.ada, &shared, "0", "Calendar", "workspace").await;
    w.page(w.ada, &private, "0", "Diary", "private").await;
    w.page(w.bob, &other, "0", "Handbook", "workspace").await;
    let chat = w.ok(w.ada,"saved.add", json!({"app":"Editor","session":"meeting","part":1,
        "title":"SecretTitle","text":"☃ Before secretquote\n  confirmed after","started_at":"2026-12-29T10:00:00Z"})).await;
    let cid = s(&chat["id"]);
    let source = format!("saved:{cid}");
    let proof = json!({"note":"secretnote", "source_ref":source,"quote":"secretquote confirmed"});
    let make = |page: &str| {
        json!({"id":id(),"page":page,"kind":"decision","text":"Orchards open in June",
        "source_ref":source,"source":"secretlabel","quote":"secretquote confirmed","valid_from":soon(-60)})
    };
    let save = json!({"id":shared,"expected":"1","slug":"calendar","title":"Calendar","markdown":"Summer",
        "purpose":"knowledge","scope":"workspace","evidence":proof});
    let secret = |value: &str| {
        for word in [
            "SecretTitle",
            "secretquote",
            "secretnote",
            "secretlabel",
            cid,
        ] {
            assert!(!value.contains(word), "{word} in {value}");
        }
    };
    for page in [&shared, &private] {
        assert_eq!(w.err(agent, "fact.record", make(page)).await, Forbidden);
    }
    assert_eq!(w.err(agent, "page.save", save.clone()).await, NotFound);
    assert_eq!(
        w.ok(w.ada, "proposal.list", json!({})).await["total_count"],
        0
    );
    w.policy(agent, json!({"pages":true})).await;
    for who in [limited, w.bob, w.bob_agent] {
        assert_eq!(w.err(who, "fact.record", make(&shared)).await, NotFound);
    }
    assert_eq!(w.err(agent, "fact.record", make(&other)).await, Forbidden);
    for text in ["SecretTitle", "missing", "   "] {
        let mut bad = make(&shared);
        bad["quote"] = json!(text);
        assert_eq!(w.err(agent, "fact.record", bad).await, InvalidInput);
    }
    let mut bad = save.clone();
    bad["evidence"]["quote"] = json!("SecretTitle");
    assert_eq!(w.err(agent, "page.save", bad).await, InvalidInput);
    w.ok(agent, "page.save", save).await;
    w.ok(w.ada, "fact.record", make(&private)).await;
    w.ok(agent, "fact.record", make(&private)).await;
    assert_eq!(
        w.err(w.bob, "fact.list", json!({"page":private})).await,
        NotFound
    );
    let people = [w.ada, agent, limited, w.bob, w.bob_agent];
    let mut before = vec![];
    for who in people {
        before.push(snapshot(&w, who, 100).await);
    }
    let input = make(&shared);
    let key = id();
    let made = w.again(agent, "fact.record", &key, &input).await.unwrap();
    assert_eq!(made["source"], "SecretTitle");
    assert_eq!(made["quote"], "secretquote confirmed");
    assert_eq!(made["source_ref"], source);
    assert_eq!(
        made,
        w.again(agent, "fact.record", &key, &input).await.unwrap()
    );
    for (who, old) in people.into_iter().zip(&before) {
        let allowed = who.connection == w.ada.connection || who.connection == agent.connection;
        let history = w.ok(who, "page.history", json!({"page":shared})).await;
        let facts = w.ok(who, "fact.list", json!({"page":shared})).await;
        let search = w
            .ok(who, "search", json!({"query":"Orchards","kinds":["fact"]}))
            .await;
        let event = w.last_event(who, "fact.record").await;
        secret(&event.to_string());
        secret(
            &w.ok(who, "page.get", json!({"ref":"wiki:calendar"}))
                .await
                .to_string(),
        );
        assert!(event.to_string().contains("Orchards"));
        assert_eq!(history["items"][0]["evidence"].is_object(), allowed);
        assert_eq!(facts["total_count"], 1);
        assert!(search.to_string().contains("Orchards"));
        let now = snapshot(&w, who, 100).await;
        let replay = delta(&w, who, old).await.unwrap();
        assert_eq!(now.rows, replay.rows);
        let dump = format!("{:?}", now.rows);
        assert!(dump.contains("Orchards"));
        if allowed {
            assert_eq!(facts["items"][0], made);
            assert_eq!(history["items"][0]["evidence"], proof);
            assert!(search.to_string().contains(&source));
            for word in ["SecretTitle", "secretquote", cid] {
                assert!(dump.contains(word));
            }
        } else {
            assert_eq!(facts["items"][0]["source"], "Saved chat, 29 Dec 2026");
            assert!(dump.contains("Saved chat, 29 Dec 2026"));
            secret(&dump);
            for v in [facts, history, search] {
                secret(&v.to_string());
            }
        }
    }
    let frames: String =
        sqlx::query_scalar("SELECT json_agg(mutations)::text FROM sync_log WHERE workspace_id=$1")
            .bind(w.ws)
            .fetch_one(&w.admin)
            .await
            .unwrap();
    secret(&frames);
    for table in ["operation_receipts", "audit_events"] {
        let rows: String = sqlx::query_scalar(&format!(
            "SELECT json_agg(t)::text FROM {table} t WHERE workspace_id=$1 AND op='fact.record'"
        ))
        .bind(w.ws)
        .fetch_one(&w.admin)
        .await
        .unwrap();
        secret(&rows);
    }
    w.trust(agent, false).await;
    secret(
        &w.again(agent, "fact.record", &key, &input)
            .await
            .unwrap()
            .to_string(),
    );
    w.trust(agent, true).await;
    w.ok(
        w.ada,
        "page.review",
        json!({"id":shared,"expected":"2","action":"fix"}),
    )
    .await;
    assert_eq!(w.err(agent, "fact.record", make(&shared)).await, Forbidden);
    w.policy(agent, json!({"pages":true,"commit":false})).await;
    assert_eq!(w.err(agent, "fact.record", make(&private)).await, Forbidden);
    let prior = snapshot(&w, w.ada, 100).await;
    w.ok(w.ada, "saved.delete", json!({"id":cid,"expected":"1"}))
        .await;
    assert_eq!(delta(&w, w.ada, &prior).await, Err(CursorExpired));
    let kept = w.ok(w.ada, "fact.list", json!({"page":shared})).await;
    assert!(kept.to_string().contains("chat is gone"));
    assert!(kept.to_string().contains("Orchards"));
    secret(&kept.to_string());
    secret(&format!("{:?}", snapshot(&w, w.ada, 100).await.rows));
    secret(
        &w.ok(w.ada, "page.history", json!({"page":shared}))
            .await
            .to_string(),
    );
    assert_eq!(w.err(w.ada, "fact.record", make(&shared)).await, NotFound);
}

#[tokio::test]
async fn redaction_changes_one_part_and_never_republishes_the_original() {
    let w = World::new().await;
    let agent = w.ada_agent;
    let limited = w.connect(agent.actor).await;
    w.trust(agent, true).await;
    w.trust(w.bob_agent, true).await;
    let original = json!({"app":"Editor","session":"notes","part":1,
        "title":"canary-T2 and canary-T2","text":"☃ canary-T2canary-T2 CANARY-T2 ababa [REDACTED] ☃",
        "note":"Prefixcanary-T2suffix ☃"});
    let part = w.ok(w.ada, "saved.add", original.clone()).await;
    let mut another = original.clone();
    another["part"] = json!(2);
    let other = w.ok(w.ada, "saved.add", another).await;
    let cid = s(&part["id"]);
    let page = id();
    w.page(w.ada, &page, "0", "Notes", "workspace").await;
    let fact = json!({"id":id(),"page":page,"kind":"note","text":"Keep this sentence",
        "source_ref":format!("saved:{cid}"),"quote":"canary-T2","valid_from":soon(-30)});
    let fkey = id();
    let made = w.again(w.ada, "fact.record", &fkey, &fact).await.unwrap();
    assert_eq!(made["quote"], "canary-T2");
    let before = snapshot(&w, w.ada, 100).await;
    let op = "saved.redact";
    let redact = json!({"id":cid,"expected":"1","passages":["canary-T2","☃","aba","canary-T2","removed","not found"]});
    for who in [w.bob, w.bob_agent, limited] {
        assert_eq!(w.err(who, op, redact.clone()).await, NotFound);
    }
    w.policy(agent, json!({"commit":false})).await;
    assert_eq!(w.err(agent, op, redact.clone()).await, Forbidden);
    w.policy(agent, json!({})).await;
    for invalid in [
        json!([]),
        json!([""]),
        json!(vec!["x"; 51]),
        json!(["bad\u{0}"]),
    ] {
        let bad = json!({"id":cid,"expected":"1","passages":invalid});
        assert_eq!(w.err(agent, op, bad).await, InvalidInput);
    }
    let key = id();
    let counts = json!({"transcript":5,"title":2,"note":2});
    for _ in 0..2 {
        assert_eq!(w.again(agent, op, &key, &redact).await.unwrap(), counts);
    }
    let changed = json!({"id":cid,"expected":"1","passages":["different"]});
    assert!(matches!(
        w.again(agent, op, &key, &changed).await,
        Err(IdempotencyConflict)
    ));
    assert_eq!(w.err(w.ada, op, redact.clone()).await, StaleRevision);
    assert_eq!(delta(&w, w.ada, &before).await, Err(CursorExpired));
    let current = snapshot(&w, w.ada, 100).await;
    assert!(!format!("{:?}", current.rows).contains("canary-T2"));
    let replay = w.again(w.ada, "fact.record", &fkey, &fact).await.unwrap();
    assert_eq!(replay["source"], "[removed] and [removed]");
    assert!(replay.get("quote").is_none());
    let retry = w.ok(agent, "saved.add", original.clone()).await;
    assert_eq!(retry["id"], cid);
    assert_eq!(retry["rev"], "2");
    let stored = w.ok(agent, "saved.get", json!({"id":cid})).await;
    assert_eq!(
        stored["text"],
        "[removed] [removed][removed] CANARY-T2 [removed] [REDACTED] [removed]"
    );
    assert_eq!(stored["note"], "Prefix[removed]suffix [removed]");
    assert_eq!(stored["chat"]["title"], "[removed] and [removed]");
    let untouched = w.ok(w.ada, "saved.get", json!({"id":other["id"]})).await;
    assert_eq!(untouched["text"], original["text"]);
    assert_eq!(untouched["chat"]["rev"], "1");
    assert_eq!(
        w.count("SELECT count(*) FROM saved_chats WHERE workspace_id=$1")
            .await,
        2
    );
    assert_eq!(w.count("SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op='saved.redact' AND subjects='{}' AND safe_changes='[]' AND NOT undoable").await,1);
    for table in ["operation_receipts", "audit_events", "sync_log"] {
        let rows: String = sqlx::query_scalar(&format!(
            "SELECT json_agg(t)::text FROM {table} t WHERE workspace_id=$1"
        ))
        .bind(w.ws)
        .fetch_one(&w.admin)
        .await
        .unwrap();
        for secret in ["canary-T2", "not found", "☃"] {
            assert!(!rows.contains(secret), "{table}");
        }
    }
    w.trust(agent, false).await;
    assert!(matches!(
        w.again(agent, op, &key, &redact).await,
        Err(NotFound)
    ));
    let max = json!({"id":cid,"expected":"2","passages":vec!["no match";50]});
    assert_eq!(
        w.ok(w.ada, op, max).await,
        json!({"transcript":0,"title":0,"note":0})
    );
    assert_eq!(
        w.ok(w.ada, "saved.get", json!({"id":cid})).await["chat"]["rev"],
        "3"
    );
    let granted:Vec<String>=sqlx::query_scalar("SELECT column_name::text FROM information_schema.columns
        WHERE table_name='saved_chats' AND table_schema='public'
        AND has_column_privilege('zack_runtime','saved_chats',column_name,'UPDATE') ORDER BY column_name")
        .fetch_all(&w.admin).await.unwrap();
    assert_eq!(
        granted,
        [
            "note",
            "page_ids",
            "result",
            "rev",
            "state",
            "title",
            "transcript",
            "updated_at"
        ]
    );
}

#[tokio::test]
async fn a_longer_redacted_part_can_still_be_read_to_the_end() {
    let w = World::new().await;
    let original = json!({"app":"Editor","session":"long","part":1,"title":"Log",
        "text":format!("{} end", "x".repeat(224_000))});
    let chat = w.ok(w.ada, "saved.add", original).await;
    let id = &chat["id"];
    let counts = w
        .ok(
            w.ada,
            "saved.redact",
            json!({"id":id,"expected":"1","passages":["x"]}),
        )
        .await;
    assert_eq!(counts, json!({"transcript":224_000,"title":0,"note":0}));
    let mut request = json!({"id":id});
    let mut copy = String::new();
    loop {
        let part = w.ok(w.ada, "saved.get", request.clone()).await;
        copy.push_str(s(&part["text"]));
        let Some(cursor) = part["cursor"].as_str() else {
            break;
        };
        request["cursor"] = json!(cursor);
    }
    assert!(copy == format!("{} end", "[removed]".repeat(224_000)));
}
