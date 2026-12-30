use super::{archives::call, files::connect, *};
use zack_proto::Seq;

const PAGE: &str = "40000000-0000-4000-8000-000000000001";
const FACT: &str = "42000000-0000-4000-8000-000000000003";

#[tokio::test]
async fn only_the_human_reviewer_can_find_an_unconfirmed_fact() {
    between_databases(readers).await;
}

async fn readers(source: String, target: String) {
    let (v1, v2) = seeded(&source, &target).await;
    sqlx::raw_sql(
        "UPDATE doc SET owner_id=NULL,created_by=updated_by WHERE slug='handbuch';
         UPDATE doc_entry SET text='Marigold',source='Notebook',quote='yellow',
            source_ref='Z-1',said_by='Someone',actor_id=(SELECT id FROM actor WHERE handle='bob')
            WHERE text='Maybe';
         INSERT INTO doc_entry(doc_id,at,text,source,review_state,actor_id)
            SELECT id,'2025-01-05Z',s,repeat('x',400),s::doc_entry_review,created_by
            FROM doc CROSS JOIN unnest(ARRAY['pending','rejected','reverted']) s WHERE slug='geheim';",
    ).execute(&v1).await.unwrap();
    let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
        .await
        .unwrap();
    assert!(report.applied, "{:?}", report.blockers);
    assert_eq!(report.pending_facts, 2);
    assert_eq!(report.tables["doc_entry"].skipped, 2);
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM memory_facts f JOIN pages p ON p.id=f.page_id
        WHERE f.scope='private' AND f.owner_id=p.owner_id AND f.unconfirmed_digest IS NOT NULL"
        )
        .await,
        2
    );
    assert_eq!(count(&v2,"SELECT count(*) FROM legacy_records WHERE source_table='doc_entry'
        AND data->>'text' IN ('rejected','reverted') AND private_to=(SELECT id FROM actors WHERE handle='bob')").await,2);
    let ada = connect(&v2, "ada", true).await;
    let bob = connect(&v2, "bob", true).await;
    let agent = connect(&v2, "ada-agent", true).await;
    let limited = connect(&v2, "ada-agent", false).await;
    let runtime = PgPool::connect_with(
        target
            .parse::<sqlx::postgres::PgConnectOptions>()
            .unwrap()
            .options([("role", "zack_runtime")]),
    )
    .await
    .unwrap();
    let core = Core::new(runtime.clone(), None);
    let private = call(
        &core,
        bob,
        "fact.list",
        json!({"page":"40000000-0000-4000-8000-000000000002"}),
    )
    .await
    .unwrap();
    assert_eq!(private["total_count"], 1);
    assert_eq!(private["items"][0]["source"], "x".repeat(400));
    for who in [ada, bob, agent, limited] {
        let owner = who.actor == ada.actor;
        for history in [true, false] {
            let list = call(
                &core,
                who,
                "fact.list",
                json!({"page":PAGE,"history":history}),
            )
            .await
            .unwrap();
            assert_eq!(
                list["total_count"],
                1 + u32::from(history) + u32::from(owner)
            );
            if owner {
                let fact = &list["items"][0];
                assert_eq!(fact["id"], FACT);
                assert_eq!(fact["text"], "Marigold");
                assert_eq!(fact["source"], "Notebook (Nobody confirmed this in v1)");
                assert_eq!(
                    fact["source_ref"],
                    "issue:30000000-0000-4000-8000-000000000001"
                );
                assert_eq!(fact["quote"], "yellow");
                assert_eq!(fact["author"], json!(bob.actor));
                assert_eq!(fact["valid_from"], "2025-01-06T00:00:00Z");
            } else {
                assert!(!list.to_string().contains(FACT));
            }
        }
        let hits = call(&core, who, "search", json!({"query":"Marigold"}))
            .await
            .unwrap();
        assert_eq!(hits.to_string().contains(FACT), owner);
        let export = zack_core::sync::sync_page(&runtime, who, Seq::ZERO, None, Some(500), None)
            .await
            .unwrap();
        assert_eq!(json!(export).to_string().contains("Marigold"), owner);
        for (op, input) in [
            ("page.history", json!({"page":PAGE})),
            (
                "page.get",
                json!({"ref":format!("page:{PAGE}"),"version":"2"}),
            ),
        ] {
            let result = call(&core, who, op, input).await.unwrap();
            assert!(!result.to_string().contains("Marigold"));
        }
    }
}

#[tokio::test]
async fn a_later_review_changes_only_untouched_facts() {
    between_databases(repeat).await;
}

async fn repeat(source: String, target: String) {
    let (v1, v2) = seeded(&source, &target).await;
    sqlx::raw_sql("INSERT INTO doc_entry(doc_id,at,text,source,review_state,actor_id)
        SELECT id,'2025-01-08Z',word,'Book','pending',created_by FROM doc
        CROSS JOIN unnest(ARRAY['Approved','Refused','Withdrawn','Local','Earlier']) word WHERE slug='handbuch'")
        .execute(&v1).await.unwrap();
    let run = async |dry| {
        let report = migrate_v1(&source, Some(&v2), dry, Some(KEK), None)
            .await
            .unwrap();
        assert!(report.blockers.is_empty(), "{:?}", report.blockers);
        assert_eq!(report.applied, !dry);
        report
    };
    assert_eq!(run(false).await.pending_facts, 6);
    assert_eq!(run(false).await.pending_facts, 0);
    sqlx::raw_sql(
        "UPDATE doc_entry SET review_state='accepted' WHERE text IN ('Approved','Local');
        UPDATE doc_entry SET review_state='accepted',text='Corrected' WHERE text='Maybe';
        UPDATE doc_entry SET review_state='rejected' WHERE text='Refused';
        UPDATE doc_entry SET review_state='reverted' WHERE text='Withdrawn';
        UPDATE doc_entry SET text='Later' WHERE text='Earlier'",
    )
    .execute(&v1)
    .await
    .unwrap();
    sqlx::query("UPDATE memory_facts SET text='Changed locally' WHERE text='Local'")
        .execute(&v2)
        .await
        .unwrap();
    assert_eq!(run(true).await.pending_facts, 1);
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM memory_facts WHERE unconfirmed_digest IS NOT NULL"
        )
        .await,
        6
    );
    assert_eq!(run(false).await.pending_facts, 1);
    let again = run(false).await;
    assert!(again.tables.values().all(|t| t.imported == 0));
    assert_eq!(again.rest.changes(), 0);
    assert_eq!(count(&v2, "SELECT count(*) FROM memory_facts").await, 6);
    assert_eq!(count(&v2,"SELECT count(*) FROM memory_facts WHERE text IN ('Approved','Corrected')
        AND scope='workspace' AND unconfirmed_digest IS NULL AND rev=2 AND source IN ('Book','chat')").await,2);
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM memory_facts WHERE text IN ('Changed locally','Later')
        AND scope='private' AND unconfirmed_digest IS NOT NULL"
        )
        .await,
        2
    );
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM legacy_records WHERE source_table='doc_entry'
        AND data->>'text' IN ('Withdrawn','Refused')"
        )
        .await,
        2
    );
    assert_eq!(count(&v2,"SELECT count(*) FROM search_documents WHERE normalized_text IN ('refused','withdrawn','earlier','maybe')").await,0);
    sqlx::query("UPDATE doc_entry SET review_state='accepted' WHERE text='Later'")
        .execute(&v1)
        .await
        .unwrap();
    assert_eq!(run(false).await.tables["doc_entry"].imported, 1);
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM memory_facts WHERE text='Later' AND rev=3 AND scope='workspace'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn private_chat_quotes_need_both_the_fact_and_the_chat() {
    between_databases(|source,target| async move {
        let (v1,v2) = seeded(&source,&target).await;
        sqlx::raw_sql(r#"CREATE TABLE source(id uuid PRIMARY KEY,created_at timestamptz DEFAULT '2025-02-01Z',
                created_by uuid,kind text,title text,text text,meta jsonb);
            INSERT INTO source(id,created_by,kind,title,text,meta)
            SELECT md5('1')::uuid,id,'transcript','Garden','The exact words','{"origin":"fast-save"}'
               FROM actor WHERE handle='ada';
            UPDATE doc_entry SET source_ref='source:'||md5('1')::uuid,quote='exact words' WHERE text='Maybe'"#)
            .execute(&v1).await.unwrap();
        let run = async || migrate_v1(&source,Some(&v2),false,Some(KEK),None).await.unwrap();
        let report=run().await;
        assert!(report.applied,"{:?}",report.blockers);
        let ada=connect(&v2,"ada",true).await;
        let agent=connect(&v2,"ada-agent",true).await;
        let chat:Id=sqlx::query_scalar("SELECT id FROM saved_chats WHERE state='skipped'").fetch_one(&v2).await.unwrap();
        let core=Core::new(v2.clone(),None);
        for who in [ada,agent] {
            let saved=call(&core,who,"saved.get",json!({"id":chat})).await.unwrap();
            assert_eq!(saved["pages"],json!([]));
            let facts=call(&core,who,"fact.list",json!({"page":PAGE})).await.unwrap();
            if who.actor==ada.actor {
                let first=&facts["items"][0];
                assert_eq!(first["source_ref"],format!("saved:{chat}"));
                assert_eq!(first["quote"],"exact words");
                assert_eq!(first["source"],"Garden (Nobody confirmed this in v1)");
            } else {
                assert_eq!(facts["total_count"],1);
                assert!(!facts.to_string().contains("Garden"));
            }
        }
        sqlx::query("UPDATE doc_entry SET review_state='rejected' WHERE text='Maybe'").execute(&v1).await.unwrap();
        assert!(run().await.applied);
        assert_eq!(count(&v2,"SELECT count(*) FROM saved_citations").await,0);
        assert_eq!(count(&v2,"SELECT count(*) FROM audit_events WHERE op='migrate.v1'
            AND safe_changes->0->>'after'='0'").await,1);
        assert_eq!(count(&v2,"SELECT count(*) FROM legacy_records WHERE data::text LIKE '%exact words%'").await,0);
    }).await;
}
