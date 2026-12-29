use super::*;
use serde_json::Value;
use zack_proto::{ErrorCode, Seq, SyncPage};

pub(super) async fn call(
    core: &Core,
    who: Principal,
    op: &str,
    input: Value,
) -> Result<Value, ErrorCode> {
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
    between_databases(import_pages).await;
}

async fn import_pages(source: String, target: String) {
    let (v1, v2) = seeded(&source, &target).await;
    let run = async |dry| {
        migrate_v1(&source, Some(&v2), dry, Some(KEK), None)
            .await
            .unwrap()
    };
    let id: Id = sqlx::query_scalar("SELECT id FROM doc WHERE slug='handbuch'")
        .fetch_one(&v1)
        .await
        .unwrap();
    let mut text = String::new();
    for i in 0.. {
        text.push_str(&format!(
            "Chapter{i} notes о поездке{i} в город. Station {i:x}.\n"
        ));
        if text.len() >= 800_000 {
            break;
        }
    }
    sqlx::query("UPDATE doc_version SET body_md=$1 WHERE doc_id=$2")
        .bind(&text)
        .bind(id)
        .execute(&v1)
        .await
        .unwrap();
    let blocked = run(true).await;
    assert!(
        blocked
            .blockers
            .iter()
            .any(|s| s.contains(&id.to_string()) && s.contains("256 KiB"))
    );
    let current = format!("{text}{}", "x".repeat(1024 * 1024 - text.len()));
    sqlx::query(
        "UPDATE doc SET archived_at=now(),fixed=true,stand_md=NULL,body_md=$1||'!' WHERE id=$2",
    )
    .bind(&current)
    .bind(id)
    .execute(&v1)
    .await
    .unwrap();
    let blocked = run(true).await;
    assert!(
        blocked
            .blockers
            .iter()
            .any(|s| s.contains(&id.to_string()) && s.contains("1 MiB"))
    );
    sqlx::query("UPDATE doc SET body_md=$1 WHERE id=$2")
        .bind(&current)
        .bind(id)
        .execute(&v1)
        .await
        .unwrap();
    assert_eq!(run(true).await.blockers, Vec::<String>::new());
    let done = run(false).await;
    assert!(done.applied, "{:?}", done.blockers);
    assert!(run(false).await.blockers.is_empty());
    let saved: Vec<String> =
        sqlx::query_scalar("SELECT markdown FROM page_versions WHERE page_id=$1 ORDER BY rev")
            .bind(id)
            .fetch_all(&v2)
            .await
            .unwrap();
    assert!(saved == [&text, &current].map(String::as_str));
    assert_eq!(count(&v2, "SELECT count(*) FROM memory_entities e JOIN pages p ON p.id=e.object_id WHERE p.archived_at IS NOT NULL").await, 0);
    let ada = chats::connect(&v2, "ada", true).await;
    let agent = chats::connect(&v2, "ada-agent", true).await;
    let core = Core::new(v2.clone(), None);
    let restore = json!({"id":id,"expected":"2","slug":"handbuch","title":"Book","markdown":"short",
            "purpose":"knowledge","scope":"workspace","archived":false});
    assert_eq!(
        call(&core, agent, "page.save", restore.clone()).await,
        Err(ErrorCode::Forbidden)
    );
    assert_eq!(
        call(&core, ada, "page.save", restore).await,
        Err(ErrorCode::TooLarge)
    );
    assert_eq!(
        call(&core, ada, "page.get", json!({"ref":format!("page:{id}")})).await,
        Err(ErrorCode::NotFound)
    );
    assert_eq!(
        call(&core, ada, "page.history", json!({"page":id})).await,
        Err(ErrorCode::NotFound)
    );
    assert!(
        snapshot(&v2, ada)
            .await
            .objects
            .unwrap()
            .iter()
            .all(|row| row.id != id)
    );
    let original: String = sqlx::query_scalar(
        "SELECT markdown FROM pages WHERE id=$1 AND archived_at IS NOT NULL AND rev=2",
    )
    .bind(id)
    .fetch_one(&v2)
    .await
    .unwrap();
    assert!(original == current);
}

#[tokio::test]
async fn imported_drafts_without_a_deadline_stay_pending() {
    between_databases(import_drafts).await;
}

async fn import_drafts(source: String, target: String) {
    let (v1, v2) = seeded(&source, &target).await;
    sqlx::query("INSERT INTO task(id,num,title,status,creator_id,expires_at)
            SELECT gen_random_uuid(),21,'Timed draft','draft',creator_id,'2099-01-01Z' FROM task WHERE status='draft'")
            .execute(&v1).await.unwrap();
    let done = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
        .await
        .unwrap();
    assert!(done.applied, "{:?}", done.blockers);
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM proposals WHERE kind='draft' AND expires_at IS NULL"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM proposals WHERE kind='draft' AND expires_at='2099-01-01Z'"
        )
        .await,
        1
    );
    sqlx::query(
        "UPDATE proposals SET expires_at=now()-interval '1 hour' WHERE expires_at IS NOT NULL",
    )
    .execute(&v2)
    .await
    .unwrap();
    let ada = chats::connect(&v2, "ada", true).await;
    let bob = chats::connect(&v2, "bob", true).await;
    let core = Core::new(v2.clone(), None);
    let pending = async |who| {
        call(&core, who, "proposal.list", json!({"state":"pending"}))
            .await
            .unwrap()
    };
    assert_eq!(pending(ada).await["total_count"], 1);
    assert_eq!(pending(bob).await["total_count"], 0);
    let swept = zack_core::sweep::sweep_workspace(&core, done.workspace)
        .await
        .unwrap();
    assert_eq!(swept.proposals, 1);
    let draft = pending(ada).await["items"][0].clone();
    assert_eq!(draft["expires_at"], "9999-12-31T23:59:59Z");
    let cards = call(&core, ada, "inbox.list", json!({})).await.unwrap();
    assert_eq!(cards["total_count"], 1);
    assert_eq!(cards["items"][0]["id"], draft["id"]);
    assert!(cards["items"][0]["expires_at"].is_null());
    let issues = call(
        &core,
        ada,
        "issue.list",
        json!({"filter":{"include_drafts":true}}),
    )
    .await
    .unwrap();
    assert!(
        issues["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["title"] == "Draft" && i["expires_at"].is_null())
    );
    let replica = snapshot(&v2, ada).await;
    assert!(
        replica
            .objects
            .unwrap()
            .iter()
            .any(|r| json!(r.id) == draft["id"] && json!(r.data) == draft)
    );
    let approve = json!({"id":draft["id"],"expected":"1","decision":"approve"});
    assert_eq!(
        call(&core, bob, "proposal.resolve", approve.clone()).await,
        Err(ErrorCode::NotFound)
    );
    call(&core, ada, "proposal.resolve", approve).await.unwrap();
}
