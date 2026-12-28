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
