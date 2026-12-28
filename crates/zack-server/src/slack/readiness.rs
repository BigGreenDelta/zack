use super::*;

impl Lab {
    async fn private(&self, issue: Id) {
        self.sql("UPDATE connections SET scopes=ARRAY['private'] WHERE workspace_id=$1")
            .await;
        self.op(
            self.a,
            "issue.update",
            json!({"id":issue,"expected":"1","patch":{"scope":"private","assignee":self.a.actor}}),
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

#[tokio::test]
async fn completion_wakes_another_installation_of_the_same_agent() {
    let l = setup().await;
    l.sql(r#"UPDATE actors SET policy='{"complete":true,"commit":true}' WHERE workspace_id=$1 AND kind='agent'"#).await;
    let work = l.issue(l.agent.actor).await;
    let blocked = l.issue(l.agent.actor).await;
    l.op(
        l.a,
        "issue.relate",
        json!({"id":work,"to":blocked,"relation":"blocks","expected":"1","remove":false}),
    )
    .await;
    let connection=sqlx::query_scalar("INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'another','test','') RETURNING id")
         .bind(l.ws).bind(l.agent.actor).fetch_one(&l.db).await.unwrap();
    let waiting = Principal {
        connection,
        ..l.agent
    };
    l.op(waiting,"session.beat",json!({"session_id":Id::new_v4(),"state":"waiting_for_human","listener":true,"issue":blocked})).await;
    let since: i64 = sqlx::query_scalar("SELECT sync_seq FROM workspaces WHERE id=$1")
        .bind(l.ws)
        .fetch_one(&l.db)
        .await
        .unwrap();
    l.op(l.agent,"issue.transition",json!({"id":work,"status":"done","expected":"2","evidence":{"note":"done","source_ref":format!("issue:{work}")}})).await;
    let wake = l
        .op(
            waiting,
            "request.wait",
            json!({"since":since.to_string(),"seconds":0}),
        )
        .await;
    assert_eq!(wake["items"][0]["subject"], format!("issue:{work}"));
}

#[tokio::test]
async fn complete_negative_history_retries_an_open_question_only() {
    let l = setup().await;
    l.ask().await;
    l.issue(l.b.actor).await;
    l.finish_assignment_window().await;
    for _ in 0..2 {
        let job = claim(&l.app, l.ws).await.unwrap().unwrap();
        let mut tx = l.app.scoped(l.ws, job.person).await.unwrap();
        reserve(
            &mut tx,
            &job,
            1,
            if job.person == l.a.actor { "DA" } else { "DB" },
            true,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
    l.pending().await;
    l.drain().await;
    assert_eq!(
        l.count("status='parked' AND reason='unknown_delivery'")
            .await,
        1
    );
    let f = l.fake.lock().unwrap();
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.posts[0].1["channel"], "DA");
}

#[tokio::test]
async fn recover_before_recipient_checks_and_keep_private_link() {
    for case in ["muted", "removed", "quiet", "excluded"] {
        let mut l = setup().await;
        let issue = l.issue(l.a.actor).await;
        let id = Id::new_v4();
        l.op(l.agent,"request.ask",json!({"id":id,"issue":issue,"to":l.a.actor,"question":"Deploy now?","options":["Yes"],"deadline":soon()})).await;
        let job = claim(&l.app, l.ws).await.unwrap().unwrap();
        let ts = deliver(&l.app, &job).await.unwrap();
        match case {
            "muted" => {
                l.sql("UPDATE actors SET slack_muted=true WHERE workspace_id=$1")
                    .await
            }
            "quiet" => l.quiet().await,
            "excluded" => {
                Arc::get_mut(&mut l.app).unwrap().config.slack_delivery =
                    Some(l.b.actor.to_string());
                start(&l.app).await.unwrap();
            }
            _ => l.fake.lock().unwrap().deleted = true,
        }
        l.pending().await;
        l.drain().await;
        l.private(issue).await;
        l.drain().await;
        let f = l.fake.lock().unwrap();
        assert_eq!(f.posts.len(), 1);
        assert_eq!(f.edits.len(), 1, "{case}");
        let m = &f.edits[0];
        assert_eq!(m["ts"], ts);
        assert_eq!(
            m["blocks"][0]["text"]["text"],
            "A private question needs your answer."
        );
        assert!(m.to_string().contains(&format!("approve/{id}")));
        assert!(!m.to_string().contains("Deploy"));
    }
}

impl Lab {
    pub(super) async fn answer(&self, id: Id) {
        self.op(
            self.a,
            "request.answer",
            json!({"id":id,"expected":"1","reply":{"type":"answer","text":"Yes"}}),
        )
        .await;
    }
}

#[tokio::test]
async fn decision_card_contains_the_choice_and_becomes_a_receipt() {
    let l = setup().await;
    let issue = l.issue(l.a.actor).await;
    let id = Id::new_v4();
    let deadline = soon();
    l.op(l.agent,"request.ask",json!({"id":id,"issue":issue,"to":l.a.actor,"question":"Proceed?","options":["Yes","No"],"recommended":"No","fallback":"Hold release","deadline":deadline})).await;
    l.sql("UPDATE requests SET created_at=now()-interval '12 minutes' WHERE workspace_id=$1")
        .await;
    let m = l.last().await;
    let choices = &m["blocks"][1]["elements"];
    assert_eq!(choices[0]["text"]["text"], "Yes");
    assert!(choices[0]["style"].is_null());
    assert_eq!(choices[1]["text"]["text"], "No");
    assert_eq!(choices[1]["style"], "primary");
    let context = m["blocks"][2]["text"]["text"].as_str().unwrap();
    for field in [
        "worker",
        "Z-",
        "Deploy",
        "Waiting 12 min",
        "Hold release",
        &deadline.format("%Y-%m-%d %H:%M UTC").to_string(),
    ] {
        assert!(context.contains(field), "{field}");
    }
    assert_eq!(l.press(&m, "UA", "101").await.1["status"], "answered");
    l.drain().await;
    let f = l.fake.lock().unwrap();
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.edits.len(), 1);
    let edit = &f.edits[0];
    assert_eq!(edit["ts"], m["ts"]);
    assert!(edit.to_string().contains("Answered by A at "));
    for stale in ["Waiting", "zack.answer", "Hold release"] {
        assert!(!edit.to_string().contains(stale));
    }
}

#[tokio::test]
async fn app_answer_before_first_delivery_suppresses_the_dm() {
    let l = setup().await;
    let id = l.ask().await;
    l.answer(id).await;
    l.drain().await;
    assert!(l.fake.lock().unwrap().posts.is_empty());
    assert!(l.fake.lock().unwrap().edits.is_empty());
    l.ask().await;
    assert!(!l.last().await.to_string().contains("Waiting"));
}

#[tokio::test]
async fn explicit_list_and_settings_agree() {
    let mut l = setup().await;
    for value in [None, Some("all"), Some(""), Some("not-a-person")] {
        Arc::get_mut(&mut l.app).unwrap().config.slack_delivery = value.map(String::from);
        assert!(start(&l.app).await.unwrap().is_none());
        assert!(
            l.page("/slack")
                .await
                .contains("No one receives Slack messages today.")
        );
    }
    l.ask().await;
    Arc::get_mut(&mut l.app).unwrap().config.slack_delivery = Some(l.a.actor.to_string());
    start(&l.app).await.unwrap();
    l.app
        .slack
        .heartbeat
        .store(Utc::now().timestamp(), Ordering::Release);
    assert!(
        l.page("/slack")
            .await
            .contains("Receiving Slack messages today · A</p>")
    );
    l.issue(l.b.actor).await;
    l.ask().await;
    l.drain().await;
    assert_eq!(l.fake.lock().unwrap().posts.len(), 1);
    l.sql("UPDATE actors SET slack_muted=true WHERE workspace_id=$1")
        .await;
    assert!(
        l.page("/slack")
            .await
            .contains("No one receives Slack messages today.")
    );
}

#[tokio::test]
async fn outage_is_one_summary_even_after_a_crash_and_a_second_worker() {
    let l = setup().await;
    let mut ids = Vec::new();
    for _ in 0..30 {
        ids.push(l.ask().await);
    }
    l.sql("UPDATE notification_outbox SET attempts=12,created_at=now()-interval '20 hours' WHERE workspace_id=$1").await;
    l.answer(ids[0]).await;
    let (a, b) = tokio::join!(claim(&l.app, l.ws), claim(&l.app, l.ws));
    let jobs: Vec<_> = [a.unwrap(), b.unwrap()].into_iter().flatten().collect();
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0];
    assert!(job.batch);
    deliver(&l.app, job).await.unwrap();
    l.pending().await;
    l.drain().await;
    assert_eq!(l.count("status='sent' AND reason='summarized'").await, 30);
    l.answer(ids[1]).await;
    l.drain().await;
    let f = l.fake.lock().unwrap();
    assert_eq!(f.posts.len(), 1);
    let summary = &f.posts[0].1;
    let last = f.edits.last().unwrap();
    assert_eq!(last["ts"], summary["ts"]);
    assert!(
        last["text"]
            .as_str()
            .unwrap()
            .starts_with("28 open decisions")
    );
    assert!(
        summary["text"]
            .as_str()
            .unwrap()
            .starts_with("29 open decisions · Next deadline")
    );
    assert!(summary.to_string().contains("Proceed"));
    assert!(summary.to_string().contains("zack.answer"));
    assert_eq!(
        summary["blocks"][1]["elements"][0]["action_id"],
        "zack.open"
    );
}

#[tokio::test]
async fn retry_summary_stays_with_one_recipient_and_rechecks_state() {
    let l = setup().await;
    let a = l.ask().await;
    l.ask().await;
    l.ask().await;
    l.sql("UPDATE notification_outbox SET created_at=now()-interval '6 minutes' WHERE workspace_id=$1").await;
    l.fake.lock().unwrap().error = 503;
    l.drain().await;
    l.answer(a).await;
    l.issue(l.b.actor).await;
    l.pending().await;
    l.drain().await;
    let f = l.fake.lock().unwrap();
    assert_eq!(f.posts.len(), 2);
    assert!(f.posts.iter().any(|(_, m)| m["channel"] == "DA"
        && m["text"].as_str().unwrap().starts_with("2 open decisions")));
    assert!(
        f.posts
            .iter()
            .any(|(_, m)| m["channel"] == "DB" && m.to_string().contains("Deploy"))
    );
}

#[tokio::test]
async fn live_questions_remain_individually_actionable() {
    let l = setup().await;
    for _ in 0..3 {
        l.ask().await;
    }
    l.drain().await;
    let f = l.fake.lock().unwrap();
    assert_eq!(f.posts.len(), 3);
    assert!(
        f.posts
            .iter()
            .all(|(_, m)| m.to_string().contains("zack.answer"))
    );
}

#[tokio::test]
async fn quiet_hours_release_unsent_groups_and_new_questions_keep_their_buttons() {
    let l = setup().await;
    for _ in 0..3 {
        l.ask().await;
    }
    l.sql("UPDATE notification_outbox SET created_at=now()-interval '10 minutes' WHERE workspace_id=$1").await;
    l.quiet().await;
    l.drain().await;
    assert_eq!(
        l.count("status='pending' AND reason='quiet_hours' AND slack_batch IS NULL")
            .await,
        3
    );
    l.sql("UPDATE actors SET slack_start=slack_end WHERE workspace_id=$1")
        .await;
    l.pending().await;
    l.drain().await;
    assert_eq!(l.fake.lock().unwrap().posts.len(), 3);
}
