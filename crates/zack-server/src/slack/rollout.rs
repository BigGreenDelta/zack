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
