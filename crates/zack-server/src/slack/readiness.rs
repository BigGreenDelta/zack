use super::*;

impl Lab {
    async fn private(&self, issue: Id) {
        self.sql("UPDATE connections SET scopes=ARRAY['private'] WHERE workspace_id=$1")
            .await;
        self.op(
            self.a,
            "issue.update",
            json!({"id":issue,"expected":"1","patch":{"scope":"private"}}),
        )
        .await;
    }
}

#[tokio::test]
async fn privacy_survives_disable_exclusion_and_reinstall() {
    for case in ["off", "excluded", "reconnect", "different_bot"] {
        let mut l = setup().await;
        let id = l.issue(l.b.actor).await;
        let post = l.last().await;
        match case {
            "off" => {
                Arc::get_mut(&mut l.app).unwrap().config.slack_delivery = None;
                start(&l.app).await.unwrap();
            }
            "excluded" => {
                Arc::get_mut(&mut l.app).unwrap().config.slack_delivery =
                    Some(l.a.actor.to_string());
                start(&l.app).await.unwrap();
            }
            _ => {
                let (cid, rev) = sqlx::query_as(
                    "SELECT id,rev FROM connectors WHERE workspace_id=$1 AND enabled",
                )
                .bind(l.ws)
                .fetch_one(&l.db)
                .await
                .unwrap();
                disconnect(&l.app, l.ws, cid, rev, "disconnected")
                    .await
                    .unwrap();
                if case == "different_bot" {
                    l.sql("UPDATE connectors SET slack_bot='B2' WHERE workspace_id=$1")
                        .await;
                }
            }
        }
        l.private(id).await;
        match case {
            "off" => l.enable().await,
            "excluded" => (),
            _ => l.install().await,
        }
        for _ in 0..2 {
            start(&l.app).await.unwrap();
            l.drain().await;
        }
        let f = l.fake.lock().unwrap();
        assert_eq!(f.posts.len(), 1);
        assert_eq!(
            f.edits.len(),
            usize::from(case != "different_bot"),
            "{case}"
        );
        for edit in &f.edits {
            assert_eq!(edit["ts"], post["ts"]);
            assert_eq!(edit["channel"], post["channel"]);
            assert_eq!(edit["text"], "This item is now private.");
        }
    }
}
