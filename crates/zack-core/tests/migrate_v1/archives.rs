use super::*;
use serde_json::Value;
use zack_proto::{ErrorCode, Seq, SyncPage};

async fn call(core: &Core, who: Principal, op: &str, input: Value) -> Result<Value, ErrorCode> {
    let envelope = Envelope {
        input: operation(op)
            .unwrap()
            .parse(&serde_json::to_vec(&input).unwrap(), who.private)?,
        idempotency_key: Some(Id::new_v4().to_string()),
    };
    let deadline = Instant::now() + std::time::Duration::from_secs(20);
    match core.dispatch(who, envelope, deadline).await? {
        Output::Public(v) => Ok(v),
        _ => panic!("unexpected output"),
    }
}

async fn snapshot(pool: &PgPool, who: Principal) -> SyncPage {
    let page = zack_core::sync::sync_page(pool, who, Seq::ZERO, None, Some(500), None)
        .await
        .unwrap();
    assert!(!page.more);
    serde_json::from_value(json!(page)).unwrap()
}

#[tokio::test]
async fn large_archived_pages_keep_their_versions_without_becoming_live() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        let run = async |dry| migrate_v1(&source, Some(&v2), dry, Some(KEK), None).await.unwrap();
        let id: Id = sqlx::query_scalar("SELECT id FROM doc WHERE slug='handbuch'")
            .fetch_one(&v1).await.unwrap();
        let mut text = String::new();
        for i in 0.. {
            text.push_str(&format!("Chapter{i} notes о поездке{i} в город. Station {i:x}.\n"));
            if text.len() >= 800_000 { break; }
        }
        sqlx::query("UPDATE doc_version SET body_md=$1 WHERE doc_id=$2")
            .bind(&text).bind(id).execute(&v1).await.unwrap();
        let blocked = run(true).await;
        assert!(blocked.blockers.iter().any(|s| s.contains(&id.to_string()) && s.contains("256 KiB")));
        let current = format!("{text}{}", "x".repeat(1024*1024-text.len()));
        sqlx::query("UPDATE doc SET archived_at=now(),fixed=true,stand_md=NULL,body_md=$1||'!' WHERE id=$2")
            .bind(&current).bind(id).execute(&v1).await.unwrap();
        let blocked = run(true).await;
        assert!(blocked.blockers.iter().any(|s| s.contains(&id.to_string()) && s.contains("1 MiB")));
        sqlx::query("UPDATE doc SET body_md=$1 WHERE id=$2")
            .bind(&current).bind(id).execute(&v1).await.unwrap();
        assert_eq!(run(true).await.blockers, Vec::<String>::new());
        let done = run(false).await;
        assert!(done.applied, "{:?}", done.blockers);
        assert!(run(false).await.blockers.is_empty());
        let saved: Vec<String> = sqlx::query_scalar("SELECT markdown FROM page_versions WHERE page_id=$1 ORDER BY rev")
            .bind(id).fetch_all(&v2).await.unwrap();
        assert!(saved == [&text, &current].map(String::as_str));
        assert_eq!(count(&v2, "SELECT count(*) FROM memory_entities e JOIN pages p ON p.id=e.object_id WHERE p.archived_at IS NOT NULL").await, 0);
        let ada = chats::connect(&v2, "ada", true).await;
        let agent = chats::connect(&v2, "ada-agent", true).await;
        let core = Core::new(v2.clone(), None);
        let restore = json!({"id":id,"expected":"2","slug":"handbuch","title":"Book","markdown":"short",
            "purpose":"knowledge","scope":"workspace","archived":false});
        assert_eq!(call(&core, agent, "page.save",restore.clone()).await,Err(ErrorCode::Forbidden));
        assert_eq!(call(&core, ada, "page.save",restore).await,Err(ErrorCode::TooLarge));
        assert_eq!(call(&core, ada, "page.get", json!({"ref":format!("page:{id}")})).await,Err(ErrorCode::NotFound));
        assert_eq!(call(&core, ada, "page.history",json!({"page":id})).await,Err(ErrorCode::NotFound));
        assert!(snapshot(&v2, ada).await.objects.unwrap().iter().all(|row| row.id != id));
        let original: String = sqlx::query_scalar("SELECT markdown FROM pages WHERE id=$1 AND archived_at IS NOT NULL AND rev=2")
            .bind(id).fetch_one(&v2).await.unwrap();
        assert!(original == current);
    }).await;
}
