use super::*;

const NUMBERS: &str = "
    CREATE TABLE ours_task_number(project_id uuid,task_id uuid,number int);
    CREATE TABLE ours_project_prefix(id uuid,project_id uuid,prefix text);
    CREATE TABLE ours_prefix_claim(prefix text,project_id uuid);
    INSERT INTO ours_project_prefix SELECT gen_random_uuid(),id,'PLAN' FROM project WHERE slug='app';
    INSERT INTO ours_prefix_claim SELECT prefix,project_id FROM ours_project_prefix;
    INSERT INTO ours_task_number SELECT p.id,t.id,t.num+30 FROM task t,project p WHERE p.slug='app';";

#[tokio::test]
async fn the_preview_lists_independent_problems_together() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        sqlx::raw_sql(NUMBERS).execute(&v1).await.unwrap();
        sqlx::raw_sql("
            CREATE TABLE unexpected AS SELECT 1 AS n;
            UPDATE ours_prefix_claim SET prefix='ZCK';
            ALTER TABLE file DROP CONSTRAINT file_size;
            UPDATE file SET size=size+1;
            UPDATE doc SET body_md=repeat('x',262145) WHERE slug='handbuch';
            CREATE TABLE ours_group_member(group_id uuid, actor_id uuid);
            CREATE TABLE ours_group_project(group_id uuid, project_id uuid, level text);
            CREATE TABLE ours_agent_set(agent_id uuid);
            CREATE TABLE ours_agent_project(agent_id uuid, project_id uuid, level text);
            CREATE TABLE ours_token_limit(token_id uuid);
            INSERT INTO ours_group_project SELECT '00000000-0000-4000-8000-000000000005',id,'view' FROM project;
        ").execute(&v1).await.unwrap();
        for dry in [true,false] {
            let report=migrate_v1(&source,Some(&v2),dry,Some(KEK),None).await.unwrap();
            assert!(!report.applied);
            let problems=report.blockers.join("\n");
            for problem in ["unexpected","reserved issue prefixes","size does not match","256 KiB","from view to edit"] {
                assert!(problems.contains(problem), "{problem} missing in {problems}");
            }
            assert_eq!(count(&v2, "SELECT count(*) FROM workspaces").await, 0);
        }
    }).await;
}

#[tokio::test]
async fn a_large_import_keeps_reviews_and_private_citations_across_a_repeat() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        sqlx::raw_sql(include_str!("../fixtures/v1_chats.sql")).execute(&v1).await.unwrap();
        sqlx::raw_sql(NUMBERS).execute(&v1).await.unwrap();
        sqlx::raw_sql("
            UPDATE doc SET body_md='/api/v1/files/'||(SELECT id FROM file),
                fixed=true,verified_by=created_by,verified_at='2025-02-01Z',stale_flagged_at='2025-02-02Z'
                WHERE slug='handbuch';
            INSERT INTO doc(slug,title,body_md,created_by,updated_by,archived_at)
                SELECT 'almanac','Almanac',repeat('x',500000),id,id,now() FROM actor WHERE handle='ada';
            UPDATE doc_entry SET source='Private diary',source_ref='source:'||md5('1')::uuid,
                quote='Exact text' WHERE text='Fact 1';
            CREATE TABLE event AS SELECT gen_random_uuid() AS id, now() AS at, now() AS created_at,
                actor_id,'mcp' AS via,'write' AS op,'doc_entry' AS entity,id AS entity_id,
                'a note' AS summary,NULL::jsonb AS audience,NULL::uuid AS reverts_id,false AS proposed,
                NULL::jsonb AS before,NULL::jsonb AS after,
                jsonb_build_array(jsonb_build_object('entity','doc_entry','id',id,'after',jsonb_build_object(
                    'id',id,'docId',doc_id,'actorId',actor_id,'text',text,'source',source,'sourceRef',source_ref,'quote',quote))) AS changes
                FROM doc_entry e WHERE text='Fact 1';
        ").execute(&v1).await.unwrap();
        let run=async |dry| migrate_v1(&source,Some(&v2),dry,Some(KEK),None).await.unwrap();
        let preview=run(true).await;
        assert!(preview.blockers.is_empty(),"{:?}",preview.blockers);
        assert_eq!(count(&v2, "SELECT count(*) FROM workspaces").await, 0);
        let report=run(false).await;
        assert!(report.applied,"{:?}",report.blockers);
        assert_eq!(report.tables["source"].imported,1500);
        assert_eq!(count(&v2, "SELECT count(*) FROM saved_citations").await,375);
        assert_eq!(count(&v2, "SELECT count(*) FROM saved_citations c JOIN memory_facts f ON c.fact_id=f.id
            WHERE f.text='Fact 1' AND f.source_ref='page:'||f.page_id AND f.source IS NULL
            AND f.quote IS NULL AND c.location IS NOT NULL AND c.chat_id=md5('1')::uuid").await,1);
        assert_eq!(count(&v2, "SELECT count(*) FROM pages p JOIN page_versions v ON v.page_id=p.id AND v.rev=p.rev
            WHERE p.slug='handbuch' AND p.review=v.review AND p.review->>'fixed'='true'
            AND p.review->>'due'='true' AND p.review->>'checked_by'=p.owner_id::text").await,1);
        assert_eq!(count(&v2, "SELECT count(*) FROM files WHERE cardinality(import_links)=1").await,1);
        assert_eq!(count(&v2, "SELECT count(*) FROM pages WHERE archived_at IS NOT NULL AND length(markdown)=500000").await,1);
        assert_eq!(count(&v2, "SELECT count(*) FROM proposals WHERE expires_at IS NULL").await,1);
        assert_eq!(count(&v2, "SELECT count(*) FROM migration_map WHERE source_table='task#key' AND source_id='PLAN-37' AND target_ref LIKE 'proposal:%'").await,1);
        assert_eq!(count(&v2, "SELECT count(*) FROM legacy_records WHERE source_table='event'").await,1);
        let ada=files::connect(&v2,"ada",true).await;
        let core=Core::new(v2.clone(),None);
        let id:Id=sqlx::query_scalar("SELECT md5('1')::uuid").fetch_one(&v2).await.unwrap();
        archives::call(&core,ada,"saved.redact",json!({"id":id,"expected":"1","passages":["Exact text"]})).await.unwrap();
        let repeat=run(false).await;
        assert!(repeat.applied,"{:?}",repeat.blockers);
        assert!(repeat.tables.values().all(|t| t.imported == 0));
        assert_eq!(repeat.rest.changes(),0);
        for sql in [
            "SELECT count(*) FROM saved_chats WHERE transcript LIKE '%Exact text%'",
            "SELECT count(*) FROM legacy_records WHERE data::text ~ 'Exact text|Private diary'",
            "SELECT count(*) FROM search_documents WHERE normalized_text ~ 'exact text|private diary'",
        ] {
            assert_eq!(count(&v2,sql).await,0,"{sql}");
        }
    }).await;
}

#[tokio::test]
async fn a_wiki_check_can_quote_a_private_chat_without_naming_it_in_its_subject() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        sqlx::raw_sql(include_str!("../fixtures/v1_chats.sql"))
            .execute(&v1)
            .await
            .unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO ours_chore(subject,state,request,answer)
            VALUES('{"kind":"wiki","job":"fact_check"}','answered',
            '{"data":"{\"sources\":[{\"label\":\"Private diary\"}]}"}','{"quote":"Exact text"}')"#,
        )
        .execute(&v1)
        .await
        .unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
            .await
            .unwrap();
        assert!(report.applied, "{:?}", report.blockers);
        assert_eq!(
            count(
                &v2,
                "SELECT count(*) FROM legacy_records WHERE source_table='ours_chore'
            AND data::text ~ 'Exact text|Private diary'"
            )
            .await,
            0
        );
    })
    .await;
}
