use super::*;

#[tokio::test]
async fn stored_press_survives_an_outage_or_explains_why_it_closed() {
    for expired in [false, true] {
        let l = setup().await;
        l.ask().await;
        let msg = l.last().await;
        l.fake.lock().unwrap().fail_member = true;
        assert_eq!(l.press(&msg, "UA", "1").await.0, 503);
        for _ in 0..12 {
            l.sql("UPDATE connector_deliveries SET slack_next_attempt=now() WHERE workspace_id=$1")
                .await;
            l.fake.lock().unwrap().fail_member = true;
            webhooks::recover_answer(&l.app, l.ws).await.unwrap();
        }
        let pending:bool=sqlx::query_scalar("SELECT state='pending' AND slack_next_attempt>now()+interval '10 minutes' FROM connector_deliveries WHERE workspace_id=$1")
        .bind(l.ws).fetch_one(&l.db).await.unwrap();
        assert!(pending);
        if expired {
            l.sql("UPDATE requests SET deadline=now()-interval '1 minute' WHERE workspace_id=$1")
                .await;
            l.fake.lock().unwrap().fail_member = true;
        }
        l.sql("UPDATE connector_deliveries SET slack_next_attempt=now() WHERE workspace_id=$1")
            .await;
        webhooks::recover_answer(&l.app, l.ws).await.unwrap();
        l.drain().await;
        let f = l.fake.lock().unwrap();
        assert_eq!(f.posts.len(), 1);
        assert_eq!(f.edits.len(), 1);
        assert!(f.edits[0].to_string().contains(if expired {
            "Your answer did not arrive"
        } else {
            "Answered by A"
        }));
    }
}

#[tokio::test]
async fn silent_receipts_ignore_mute_and_quiet_and_include_the_choice() {
    for mode in ["muted", "quiet", "normal"] {
        let l = setup().await;
        l.op(l.b,"request.ask",json!({"id":Id::new_v4(),"to":l.a.actor,"question":"When?","options":["Monday","Tuesday"],"deadline":soon()})).await;
        let msg = l.last().await;
        match mode {
            "muted" => {
                l.sql("UPDATE actors SET slack_muted=true WHERE workspace_id=$1")
                    .await
            }
            "quiet" => l.quiet().await,
            _ => (),
        }
        assert_eq!(l.press(&msg, "UA", "1").await.1["status"], "answered");
        l.drain().await;
        let f = l.fake.lock().unwrap();
        assert_eq!(f.edits.len(), 1);
        assert!(f.edits[0].to_string().contains("Monday"));
        assert!(!f.edits[0].to_string().contains("zack.answer"));
        if mode == "normal" {
            assert!(f.posts[1].1.to_string().contains("Monday"));
        } else {
            assert_eq!(f.posts.len(), 1);
        }
    }
}

#[tokio::test]
async fn losing_access_removes_the_link_and_suppresses_unsent_questions() {
    let l = setup().await;
    let issue = l.issue(l.a.actor).await;
    for sent in [true, false] {
        l.op(l.a,"request.ask",json!({"id":Id::new_v4(),"issue":issue,"to":l.b.actor,"question":"Limited?","options":["Yes"],"deadline":soon()})).await;
        if sent {
            l.drain().await;
        }
    }
    l.sql("UPDATE connections SET scopes=ARRAY['private'] WHERE workspace_id=$1")
        .await;
    l.op(
        l.a,
        "issue.update",
        json!({"id":issue,"expected":"1","patch":{"scope":"private"}}),
    )
    .await;
    l.drain().await;
    let f = l.fake.lock().unwrap();
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.edits.len(), 1);
    assert_eq!(f.edits[0]["text"], "This item is now private.");
    assert!(!f.edits[0].to_string().contains("approve"));
}

#[tokio::test]
async fn visibility_read_and_unredaction_share_the_workspace_lock() {
    let l = setup().await;
    let id = l.issue(l.b.actor).await;
    l.drain().await;
    l.sql("UPDATE notification_outbox SET slack_redacted=true WHERE workspace_id=$1")
        .await;
    l.transition(l.b, id, 1, "in_progress").await;
    let job = claim(&l.app, l.ws).await.unwrap().unwrap();
    let mut blocker = l.db.begin().await.unwrap();
    let pid:i32=sqlx::query_scalar("SELECT pg_backend_pid() FROM notification_outbox WHERE workspace_id=$1 AND status='sent' FOR UPDATE")
        .bind(l.ws).fetch_one(&mut *blocker).await.unwrap();
    let check = async {
        tokio::time::timeout(Duration::from_secs(8), async {
            while !sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(pid)
            .fetch_one(&l.db)
            .await
            .unwrap()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let unlocked = sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE SKIP LOCKED")
            .bind(l.ws)
            .fetch_optional(&mut *blocker)
            .await
            .unwrap();
        blocker.rollback().await.unwrap();
        assert!(unlocked.is_none());
    };
    let (result, ()) = tokio::join!(deliver(&l.app, &job), check);
    result.unwrap();
}
