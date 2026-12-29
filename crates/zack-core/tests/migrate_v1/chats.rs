use super::*;
use serde_json::Value;
use zack_proto::ErrorCode;

pub(super) async fn connect(v2: &PgPool, handle: &str, private: bool) -> Principal {
    let (workspace, actor, connection) = sqlx::query_as(
        "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key,scopes)
         SELECT workspace_id,id,'test','test','',CASE WHEN $2 THEN '{private}' ELSE '{}' END::text[]
         FROM actors WHERE handle=$1 RETURNING workspace_id,actor_id,id")
        .bind(handle).bind(private).fetch_one(v2).await.unwrap();
    Principal {
        workspace,
        actor,
        connection,
        private,
    }
}

#[tokio::test]
async fn old_chat_addresses_keep_their_audience_and_deleted_sessions_stay_deleted() {
    between_databases(move_chats).await;
}

async fn move_chats(source: String, target: String) {
    let (v1, v2) = seeded(&source, &target).await;
    sqlx::raw_sql(include_str!("../fixtures/v1_chats.sql"))
        .execute(&v1)
        .await
        .unwrap();
    let run = async |dry| {
        migrate_v1(&source, Some(&v2), dry, Some(KEK), None)
            .await
            .unwrap()
    };
    let dry = run(true).await;
    assert!(dry.blockers.is_empty(), "{:?}", dry.blockers);
    assert_eq!(count(&v2, "SELECT count(*) FROM saved_chats").await, 0);
    let done = run(false).await;
    assert!(done.applied, "{:?}", done.blockers);
    assert_eq!(dry.tables["source"], done.tables["source"]);
    assert_eq!(dry.saved_chats, done.saved_chats);
    let report = done.saved_chats.as_ref().unwrap();
    assert_eq!(
        json!(report.by_state),
        json!({"waiting":375,"filed":375,"skipped":375,"failed":375})
    );
    assert_eq!(json!(report.by_app), json!({"Claude Code":750,"Codex":750}));
    assert_eq!(report.archive_only.values().sum::<u64>(), 7);
    assert_eq!(
        report.archive_only["filing owner does not match creator"],
        1
    );
    assert_eq!(report.archive_only["no human owner"], 1);
    assert_eq!(done.tables["source"].read, 1507);
    assert_eq!(done.tables["source"].imported, 1500);
    assert_eq!(done.tables["source"].skipped, 7);
    assert_eq!(done.rest.archive["source"].written, 7);
    assert!(!json!(done).to_string().contains("Exact text"));
    assert_eq!(count(&v2,"SELECT count(*) FROM legacy_records WHERE data::text LIKE '%private fragment%' OR data::text LIKE '%Exact text%'").await,0);
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM saved_chats WHERE digest=sha256(convert_to(transcript,'UTF8'))"
        )
        .await,
        1500
    );
    assert_eq!(count(&v2,"SELECT count(*) FROM saved_chats WHERE id=md5('2')::uuid AND part=2 AND transcript=repeat('雪',1999999)||'!' AND started_at IS NULL AND ended_at IS NULL").await,1);
    assert_eq!(count(&v2,"SELECT count(*) FROM saved_chats WHERE id=md5('1')::uuid AND started_at='2025-01-01 12:01Z'
        AND ended_at='2025-01-01 12:02Z' AND created_at='2025-02-01Z' AND updated_at='2025-02-02Z'
        AND urgent AND cardinality(page_ids)=2 AND state='filed' AND part=1").await,1);
    let runtime = PgPool::connect_with(
        target
            .parse::<sqlx::postgres::PgConnectOptions>()
            .unwrap()
            .options([("role", "zack_runtime")]),
    )
    .await
    .unwrap();
    let core = Core::new(runtime, None);
    let call = async |who: Principal, op: &str, input: Value| {
        let envelope = Envelope {
            input: operation(op)
                .unwrap()
                .parse(input.to_string().as_bytes(), who.private)
                .unwrap(),
            idempotency_key: Some(Id::new_v4().to_string()),
        };
        core.dispatch(
            who,
            envelope,
            Instant::now() + std::time::Duration::from_secs(20),
        )
        .await
        .map(|out| match out {
            Output::Public(v) => v,
            _ => panic!("unexpected output"),
        })
    };
    let ada = connect(&v2, "ada", true).await;
    let bob = connect(&v2, "bob", true).await;
    let agent = connect(&v2, "ada-agent", true).await;
    let limited = connect(&v2, "ada-agent", false).await;
    let first: Id = sqlx::query_scalar("SELECT md5('1')::uuid")
        .fetch_one(&v2)
        .await
        .unwrap();
    let original: String = sqlx::query_scalar("SELECT text FROM source WHERE id=$1")
        .bind(first)
        .fetch_one(&v1)
        .await
        .unwrap();
    let get = json!({"id":first});
    let mark = json!({"id":first,"expected":"1","state":"skipped","result":"Reviewed in v2"});
    for person in [bob, limited] {
        assert_eq!(
            call(person, "saved.get", get.clone()).await,
            Err(ErrorCode::NotFound)
        );
        assert_eq!(
            call(person, "saved.mark", mark.clone()).await,
            Err(ErrorCode::NotFound)
        );
        assert_eq!(
            call(person, "saved.list", json!({"query":"Exact text"}))
                .await
                .unwrap()["total_count"],
            0
        );
    }
    for who in [ada, agent] {
        let chat = call(who, "saved.get", get.clone()).await.unwrap();
        assert_eq!(chat["text"], original);
        assert_eq!(chat["folder"], "drafts");
        assert_eq!(chat["note"], "Keep this");
        assert_eq!(chat["chat"]["actor"], json!(agent.actor));
        assert_eq!(chat["chat"]["owner"], json!(ada.actor));
        assert_eq!(chat["pages"].as_array().unwrap().len(), 1);
    }
    call(ada, "saved.mark", mark).await.unwrap();
    let again = run(false).await;
    assert!(again.applied, "{:?}", again.blockers);
    assert_eq!(again.saved_chats, dry.saved_chats);
    assert_eq!(again.tables["source"].unchanged, 1500);
    assert!(again.tables.values().all(|t| t.imported == 0));
    assert_eq!(again.rest.changes(), 0);
    let changed = call(ada, "saved.get", get.clone()).await.unwrap();
    assert_eq!(changed["result"], "Reviewed in v2");
    assert_eq!(changed["chat"]["rev"], "2");

    // A late copy of the original still names the same part after redaction.
    let duplicate = async || {
        sqlx::query_scalar::<_, Id>(
            "INSERT INTO source(id,created_by,kind,title,text,meta)
             SELECT gen_random_uuid(),created_by,kind,title,text,meta FROM source WHERE id=$1
             RETURNING id",
        )
        .bind(first)
        .fetch_one(&v1)
        .await
        .unwrap()
    };
    let alias = duplicate().await;
    assert!(run(false).await.applied);
    let page = "40000000-0000-4000-8000-000000000001";
    for address in [first, alias] {
        let fact = json!({"id":Id::new_v4(),"page":page,"kind":"decision","text":"Keep the plan",
            "source_ref":format!("saved:{address}"),"quote":"Exact text","valid_from":"2025-02-03T00:00:00Z"});
        for who in [bob, limited] {
            assert_eq!(
                call(who, "fact.record", fact.clone()).await,
                Err(ErrorCode::NotFound)
            );
        }
        let made = call(ada, "fact.record", fact).await.unwrap();
        assert_eq!(made["source_ref"], format!("saved:{first}"));
        assert_eq!(made["quote"], "Exact text");
    }
    call(
        ada,
        "saved.redact",
        json!({"id":first,"expected":"2","passages":["Exact text","Keep this","Save 1"]}),
    )
    .await
    .unwrap();
    duplicate().await;
    for dry in [true, false, false] {
        let repeated = run(dry).await;
        assert!(repeated.blockers.is_empty(), "{:?}", repeated.blockers);
        assert_eq!(repeated.saved_chats.unwrap().duplicate_addresses, 2);
        let part = call(ada, "saved.get", get.clone()).await.unwrap();
        assert_eq!(part["text"], original.replace("Exact text", "[removed]"));
        assert_eq!(part["chat"]["title"], "[removed]");
        assert_eq!(part["note"], "[removed]");
        assert_eq!(count(&v2, "SELECT count(*) FROM saved_chats").await, 1500);
    }
    call(ada, "saved.delete", json!({"id":first,"expected":"3"}))
        .await
        .unwrap();

    // A new part has no migration receipt. Only the session marker can stop it.
    sqlx::query("INSERT INTO source(id,created_by,kind,title,text,meta)
        SELECT gen_random_uuid(),created_by,kind,'Late','Late part',meta||'{\"part\":3}'::jsonb FROM source WHERE id=$1")
        .bind(first).execute(&v1).await.unwrap();
    for dry in [true, false, false] {
        let after = run(dry).await;
        assert!(after.blockers.is_empty(), "{:?}", after.blockers);
        assert_eq!(after.saved_chats.unwrap().deleted_in_v2, 5);
        assert_eq!(after.tables["source"].imported, 0);
        assert_eq!(after.tables["source"].unchanged, 1498);
        assert_eq!(
            count(&v2, "SELECT count(*) FROM saved_chats WHERE session='same'").await,
            1
        );
        assert_eq!(
            call(ada, "saved.get", get.clone()).await,
            Err(ErrorCode::NotFound)
        );
        assert_eq!(
            call(bob, "saved.list", json!({})).await.unwrap()["total_count"],
            1
        );
    }
}

#[tokio::test]
async fn original_single_saves_and_duplicate_addresses_survive_a_repeat() {
    between_databases(|source,target| async move {
        let (v1,v2) = seeded(&source,&target).await;
        sqlx::raw_sql(r#"
            CREATE TABLE source(id uuid PRIMARY KEY,created_at timestamptz DEFAULT '2025-02-01Z',
                created_by uuid, kind text, title text, text text, meta jsonb);
            INSERT INTO source(id,created_by,kind,title,text,meta)
            SELECT md5(n::text)::uuid, id, 'transcript', 'A chat', 'Only one copy',
              CASE WHEN n=1 THEN '{"origin":"fast-save","awaitingIntake":true}'::jsonb
              ELSE '{"origin":"fast-save","session":"retry","part":2}'::jsonb END
            FROM generate_series(1,3) n CROSS JOIN actor WHERE handle='ada';
        "#).execute(&v1).await.unwrap();
        let dry = migrate_v1(&source,None,true,Some(KEK),None).await.unwrap();
        assert_eq!(dry.saved_chats.as_ref().unwrap().duplicate_addresses,1);
        for new in [3,0] {
            let result=migrate_v1(&source,Some(&v2),false,Some(KEK),None).await.unwrap();
            assert!(result.applied,"{:?}",result.blockers);
            assert_eq!(dry.saved_chats,result.saved_chats);
            assert_eq!(result.tables["source"].imported,new);
            assert_eq!(count(&v2,"SELECT count(*) FROM saved_chats").await,2);
            assert_eq!(count(&v2,"SELECT count(*) FROM saved_chats WHERE part=1 AND session='source:'||id AND state='waiting' AND app='unknown'").await,1);
            assert_eq!(count(&v2,"SELECT count(*) FROM migration_map m JOIN saved_chats c ON c.workspace_id=m.workspace_id
                AND m.target_ref='saved:'||c.id WHERE m.source_table='source'").await,3);
        }
    }).await;
}

#[tokio::test]
async fn repeated_chat_alias_keeps_its_original_target_after_filing() {
    between_databases(|source,target| async move {
        let (v1,v2) = seeded(&source,&target).await;
        sqlx::raw_sql(r#"CREATE TABLE source(id uuid PRIMARY KEY,created_at timestamptz DEFAULT '2025-02-01Z',
                created_by uuid, kind text, title text, text text, meta jsonb);
            INSERT INTO source(id,created_by,kind,title,text,meta)
            SELECT md5(n::text)::uuid, id, 'transcript', 'A chat', 'Only one copy','{"origin":"fast-save","session":"retry","part":2,"awaitingIntake":true}'::jsonb
            FROM generate_series(1,2) n CROSS JOIN actor WHERE handle='ada';"#).execute(&v1).await.unwrap();
        let first=migrate_v1(&source,Some(&v2),false,Some(KEK),None).await.unwrap();
        assert!(first.applied);
        sqlx::raw_sql("UPDATE source SET meta=meta-'awaitingIntake'").execute(&v1).await.unwrap();
        let again=migrate_v1(&source,Some(&v2),false,Some(KEK),None).await.unwrap();
        assert!(again.applied,"{:?}",again.blockers);
        assert_eq!(again.tables["source"].unchanged,2);
        assert_eq!(count(&v2,"SELECT count(*) FROM saved_chats WHERE state='waiting'").await,1);
    }).await;
}

#[tokio::test]
async fn filed_chat_wins_over_an_earlier_failed_upload() {
    between_databases(|source,target| async move {
        let (v1,v2) = seeded(&source,&target).await;
        sqlx::raw_sql(include_str!("../fixtures/v1_chats.sql")).execute(&v1).await.unwrap();
        sqlx::raw_sql("DELETE FROM source WHERE title <> 'Save 1';
            INSERT INTO source(id,created_by,kind,title,text,meta)
            SELECT '00000000-0000-4000-8000-000000000001',created_by,kind,title,text,meta FROM source;
            INSERT INTO ours_chore(subject,state)
            SELECT jsonb_build_object('kind','file','source','00000000-0000-4000-8000-000000000001','person',id),'failed'
            FROM actor WHERE handle='ada'").execute(&v1).await.unwrap();
        for _ in 0..2 {
            let result=migrate_v1(&source,Some(&v2),false,Some(KEK),None).await.unwrap();
            assert!(result.applied,"{:?}",result.blockers);
            assert_eq!(result.saved_chats.unwrap().duplicate_addresses,1);
            assert_eq!(count(&v2,"SELECT count(*) FROM saved_chats WHERE id=md5('1')::uuid AND state='filed' AND cardinality(page_ids)=2").await,1);
            assert_eq!(count(&v2,"SELECT count(*) FROM saved_chats").await,1);
        }
    }).await;
}

#[tokio::test]
async fn removed_owner_chats_are_counted_separately() {
    between_databases(|source,target| async move {
        let (v1,v2) = seeded(&source,&target).await;
        sqlx::raw_sql(r#"CREATE TABLE source(id uuid PRIMARY KEY DEFAULT gen_random_uuid(),created_at timestamptz DEFAULT '2025-02-01Z',
                created_by uuid, kind text, title text, text text, meta jsonb);
            INSERT INTO source(created_by,kind,title,text,meta)
            SELECT id,'transcript','Chat','Text','{"origin":"fast-save"}' FROM actor WHERE handle IN ('gone','ada')"#).execute(&v1).await.unwrap();
        for dry in [true,false,false] {
            let result=migrate_v1(&source,Some(&v2),dry,Some(KEK),None).await.unwrap();
            assert!(result.blockers.is_empty(),"{:?}",result.blockers);
            assert_eq!(json!(result.saved_chats)["removed_owner"],1);
        }
        assert_eq!(count(&v2,"SELECT count(*) FROM saved_chats").await,2);
    }).await;
}
