use super::*;
use zack_core::old_files;
use zack_proto::ErrorCode;

#[tokio::test]
async fn procedures_history_links_and_review_notices_have_a_home_once() {
    between_databases(wiki_and_history).await;
}

async fn wiki_and_history(source: String, target: String) {
    let (v1, v2) = seeded(&source, &target).await;
    sqlx::raw_sql(include_str!("../fixtures/v1_history.sql"))
        .execute(&v1)
        .await
        .unwrap();
    sqlx::raw_sql(r#"
          CREATE TABLE playbook AS SELECT gen_random_uuid() id,now() created_at,now() updated_at,
            'handbuch' slug,'Garden' name,'In spring' when_to_use,'Growth' hypothesis_template,
            'Height' metric,'Two feet' default_threshold,10 typical_duration_days,'Ten days' duration_label,
            '[{"title":"Plant","body":"In soil","weight":"easy","dayOffset":2,"defaultAssignee":"owner"}]'::jsonb steps,
            'Gloves' notice,null::uuid creator_id,null::timestamptz archived_at;
          INSERT INTO playbook SELECT gen_random_uuid(),now(),now(),'closed','Retired',
            '', '', '', '',1,'','[]',null,null,now();
          CREATE TABLE doc_pin AS SELECT gen_random_uuid() id,now() created_at,id doc_id,owner_id actor_id
            FROM doc WHERE slug='geheim';
          UPDATE doc SET body_md='See [[project:app|Project]]' WHERE slug='handbuch';
          INSERT INTO doc_link(from_doc_id,target_kind,target_project_id,raw_target)
             SELECT d.id,'project',p.id,'app' FROM doc d,project p WHERE d.slug='handbuch' AND p.slug='app';
          INSERT INTO doc_link(from_doc_id,target_kind,target_doc_id,raw_target,label)
             SELECT d.id,'doc',p.id,'previous-name','Read this' FROM doc d,doc p WHERE d.slug='handbuch' AND p.slug IN ('geheim','plan','old');
          INSERT INTO doc_link(from_doc_id,target_kind,target_task_id,raw_target)
             SELECT d.id,'task',t.id,'old key' FROM doc d,task t WHERE d.slug='handbuch' AND t.num IN (2,7);
          INSERT INTO doc_suggestion(doc_id,merge_doc_id,author_id,recipient_id,base,reason)
             SELECT d.id,p.id,d.updated_by,d.owner_id,'{}','Two copies of '||p.slug FROM doc d,doc p
             WHERE d.slug='handbuch' AND p.slug IN ('plan','geheim','old');
          CREATE TABLE timeline_entry(id uuid default gen_random_uuid(),created_at timestamptz default now(),
              project_id uuid,at timestamptz default '2025-05-01Z',kind text,title text,body text,actor_id uuid,task_id uuid,source_id uuid);
          INSERT INTO timeline_entry(project_id,kind,title,body,actor_id,task_id)
              SELECT p.id,'decision','In the garden','Plant trees',t.creator_id,t.id FROM project p,task t WHERE p.slug='app' AND t.num=1;
          INSERT INTO timeline_entry(project_id,kind,title,actor_id)
              SELECT p.id,'milestone','Spring launch',a.id FROM project p,actor a WHERE p.slug='app' AND a.handle='ada';
          INSERT INTO timeline_entry(kind,title,actor_id,source_id)
              SELECT 'meeting','Private meeting text',created_by,id FROM source;
          INSERT INTO timeline_entry(kind,title,actor_id,task_id)
              SELECT 'note','Draft history',creator_id,id FROM task WHERE status='draft';
        "#).execute(&v1).await.unwrap();
    let run = async |dry| {
        migrate_v1(&source, Some(&v2), dry, Some(KEK), None)
            .await
            .unwrap()
    };
    let preview = run(true).await;
    assert!(preview.blockers.is_empty(), "{:?}", preview.blockers);
    assert_eq!(count(&v2, "SELECT count(*) FROM pages").await, 0);
    let report = run(false).await;
    assert!(report.applied, "{:?}", report.blockers);
    for sql in [
            "SELECT count(*) FROM pages p JOIN page_versions v ON v.page_id=p.id AND v.markdown=p.markdown
               WHERE p.title='Garden' AND p.slug='handbuch-2' AND p.purpose='procedure'
               AND p.markdown LIKE '%In spring%Growth%Height%Two feet%Ten days%Gloves%1. Plant%In soil%Day 2 / owner / easy%'",
            "SELECT count(*) FROM pages p JOIN page_versions v ON v.page_id=p.id AND v.rev=p.rev AND v.markdown=p.markdown
               WHERE p.slug='handbuch' AND p.markdown LIKE '%[[plan|Read this]]%' AND p.markdown LIKE '%[[Z-2]]%'
               AND p.markdown NOT LIKE '%geheim%' AND p.markdown NOT LIKE '%[[old]]%' AND p.markdown NOT LIKE '%Z-7%'
               AND p.markdown NOT LIKE '%project:app%project:app%'",
            "SELECT count(*) FROM proposals WHERE frozen_input->>'title'='New title' AND frozen_input->>'markdown' LIKE '%[[plan|Read this]]%'",
            "SELECT count(*) FROM legacy_records l JOIN actors a ON a.id=l.private_to WHERE source_table='doc_pin' AND a.handle='bob'",
            "SELECT count(*) FROM requests r JOIN actors a ON a.id=r.target_id WHERE a.handle='ada'
              AND r.body->>'notice'='true' AND r.body->>'question' LIKE '%[[plan]] into [[handbuch]]%' AND r.body->>'detail'='Two copies of plan'",
            "SELECT count(*) FROM milestones m JOIN projects p ON p.id=m.project_id WHERE p.slug='app' AND m.name='Spring launch' AND due_on='2025-05-01'",
            "SELECT count(*) FROM pages p JOIN memory_facts f ON f.page_id=p.id JOIN projects j ON j.id=p.project_id
              WHERE j.slug='app' AND p.slug='timeline/app' AND f.valid_from='2025-05-01Z' AND f.kind='decision' AND f.text LIKE 'In the garden%Plant trees%[[Z-1]]%'",
    ] {
        assert_eq!(count(&v2,sql).await,1,"{sql}");
    }
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM requests WHERE body->>'notice'='true'"
        )
        .await,
        1
    );
    assert_eq!(
        count(&v2, "SELECT count(*) FROM pages WHERE title='Retired'").await,
        0
    );
    assert_eq!(
        count(
            &v2,
            "SELECT count(*) FROM memory_facts WHERE text ~ 'Private meeting text|Draft history'"
        )
        .await,
        0
    );
    let core = Core::new(v2.clone(), None);
    let bob = files::connect(&v2, "bob", true).await;
    let ada = files::connect(&v2, "ada", true).await;
    let agent = files::connect(&v2, "ada-agent", false).await;
    let cards = archives::call(&core, ada, "inbox.list", json!({}))
        .await
        .unwrap();
    assert!(
        cards
            .to_string()
            .contains("merge [[plan]] into [[handbuch]]"),
        "{cards}"
    );
    let other = archives::call(&core, bob, "request.list", json!({}))
        .await
        .unwrap();
    assert!(!other.to_string().contains("Two copies"));
    for who in [bob, agent] {
        let public = archives::call(&core, who, "page.get", json!({"ref":"wiki:handbuch"}))
            .await
            .unwrap();
        assert!(!public.to_string().contains("geheim"));
    }
    let result = archives::call(&core, bob, "page.get", json!({"ref":"wiki:handbuch"}))
        .await
        .unwrap();
    assert_eq!(
        result["links"].as_array().map(Vec::len),
        Some(3),
        "{result}"
    );
    let again = run(false).await;
    assert!(
        again.applied && again.tables.values().all(|t| t.imported == 0),
        "{again:?}"
    );
    assert_eq!(again.rest.changes(), 0);
}

#[tokio::test]
async fn draft_blockers_stay_on_the_reviewers_side_of_the_link() {
    between_databases(draft_links).await;
}

async fn draft_links(source: String, target: String) {
    let (v1, v2) = seeded(&source, &target).await;
    sqlx::raw_sql("
            UPDATE task SET body='Plan' WHERE num=7;
            INSERT INTO task(num,title,status,creator_id) SELECT 8,'Second','draft',id FROM actor WHERE handle='ada';
            INSERT INTO task(num,title,status,creator_id) SELECT 9,'Another person','draft',id FROM actor WHERE handle='bob';
            INSERT INTO task_link(from_id,to_id,created_by,kind) SELECT a.id,b.id,a.creator_id,'blocks'
             FROM task a,task b WHERE (a.num,b.num) IN ((2,7),(7,4),(7,8),(7,9));
        ").execute(&v1).await.unwrap();
    let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
        .await
        .unwrap();
    assert!(report.applied, "{:?}", report.blockers);
    let core = Core::new(v2.clone(), None);
    let ada = files::connect(&v2, "ada", true).await;
    let bob = files::connect(&v2, "bob", true).await;
    let agent = files::connect(&v2, "ada-agent", false).await;
    let page = json!({"ref":"wiki:import/z-7"});
    for who in [bob, agent] {
        assert_eq!(
            archives::call(&core, who, "page.get", page.clone()).await,
            Err(ErrorCode::NotFound)
        );
    }
    let result = archives::call(&core, ada, "page.get", page).await.unwrap();
    assert!(result.to_string().contains("Blocks [[Z-8]]"));
    assert!(!result.to_string().contains("Z-9"));
    let body:String=sqlx::query_scalar("SELECT frozen_input#>>'{fields,body}' FROM proposals WHERE frozen_input#>>'{fields,title}'='Draft'").fetch_one(&v2).await.unwrap();
    for line in [
        "Blocks [[Z-4]]",
        "Blocked by [[Z-2]]",
        "Related to [[Z-1]]",
        "About the draft",
        "[[import/z-7]]",
    ] {
        assert!(body.contains(line), "{body}");
    }
    assert!(!body.contains("Z-8") && !body.contains("Z-9"));
    assert_eq!(
        count(&v2, "SELECT count(*) FROM issues WHERE body LIKE '%Z-7%'").await,
        0
    );
    let again = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
        .await
        .unwrap();
    assert!(again.applied && again.tables.values().all(|t| t.imported == 0));
}

async fn file_references(v1: &PgPool) {
    sqlx::raw_sql("
            CREATE TABLE ours_group_member(group_id uuid,actor_id uuid);
            CREATE TABLE ours_group_project(group_id uuid,project_id uuid,level text);
            CREATE TABLE ours_agent_set(agent_id uuid);
            CREATE TABLE ours_agent_project(agent_id uuid,project_id uuid,level text);
            CREATE TABLE ours_token_limit(token_id uuid);
            INSERT INTO ours_group_project SELECT '00000000-0000-4000-8000-000000000005',id,'edit' FROM project;
            CREATE TABLE ours_file_ref(file_id uuid,source text,row_id uuid);
        ").execute(v1).await.unwrap();
}

#[tokio::test]
async fn a_suggestion_can_remove_a_link_and_an_attachment() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        sqlx::raw_sql(include_str!("../fixtures/v1_history.sql"))
            .execute(&v1)
            .await
            .unwrap();
        file_references(&v1).await;
        sqlx::raw_sql("
            DELETE FROM doc_suggestion;
            UPDATE doc SET stand_md=NULL,body_md='Intro. See [[plan]] and [shot](/api/v1/files/33000000-0000-4000-8000-000000000001)' WHERE slug='handbuch';
            INSERT INTO doc_link(from_doc_id,target_kind,target_doc_id,raw_target)
                SELECT d.id,'doc',p.id,'plan' FROM doc d,doc p WHERE d.slug='handbuch' AND p.slug='plan';
            INSERT INTO ours_file_ref SELECT id,'doc',(SELECT id FROM doc WHERE slug='handbuch') FROM file;
            INSERT INTO doc_suggestion(doc_id,author_id,recipient_id,base,body_md,reason)
                SELECT id,updated_by,owner_id,jsonb_build_object('bodyMd',body_md),'Intro.','Drop the advice' FROM doc WHERE slug='handbuch';
        ").execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert!(report.applied, "{:?}", report.blockers);
        let suggested: String = sqlx::query_scalar("SELECT frozen_input->>'markdown' FROM proposals WHERE op='page.save'")
            .fetch_one(&v2).await.unwrap();
        assert_eq!(suggested, "Intro.");
    }).await;
}

#[tokio::test]
async fn restored_links_stay_outside_code_and_preserve_the_original_audience() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        sqlx::raw_sql(include_str!("../fixtures/v1_history.sql"))
            .execute(&v1)
            .await
            .unwrap();
        file_references(&v1).await;
        sqlx::raw_sql("
            UPDATE doc SET stand_md=NULL,body_md='Run'||chr(10)||'```sh'||chr(10)||'make all' WHERE slug='handbuch';
            INSERT INTO doc_version(doc_id,title,body_md,actor_id,at)
                SELECT id,title,body_md,updated_by,'2025-01-01Z' FROM doc WHERE slug='handbuch';
            UPDATE doc_entry SET text='See [[plan|Plan]]' WHERE text='Port is 2';
            UPDATE doc_entry SET text='See [[Z-2]]' WHERE text='Maybe';
            INSERT INTO doc_link(from_doc_id,target_kind,target_doc_id,raw_target)
                SELECT d.id,'doc',p.id,'plan' FROM doc d,doc p WHERE d.slug='handbuch' AND p.slug='plan';
            INSERT INTO doc_link(from_doc_id,target_kind,target_task_id,raw_target)
                SELECT d.id,'task',t.id,'Z-2' FROM doc d,task t WHERE d.slug='handbuch' AND t.num=2;
            UPDATE doc SET body_md='~~~~md'||chr(10)||'example' WHERE slug='unlogged';
            INSERT INTO ours_file_ref SELECT id,'doc',(SELECT id FROM doc WHERE slug='unlogged') FROM file;
        ").execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert!(report.applied, "{:?}", report.blockers);
        let markdown: String = sqlx::query_scalar("SELECT markdown FROM pages WHERE slug='handbuch'")
            .fetch_one(&v2).await.unwrap();
        assert_eq!(markdown, "Run\n```sh\nmake all\n```\n\n## Links from v1\n\n[[Z-2]]\n\n[[plan]]");
        assert!(zack_memory::pages::mentions(&markdown, "Z-2"));
        let core = Core::new(v2.clone(), None);
        let ada = files::connect(&v2, "ada", true).await;
        let plan = archives::call(&core, ada, "page.get", json!({"ref":"wiki:plan"})).await.unwrap();
        assert!(plan["backlinks"].as_array().unwrap().contains(&json!("page:40000000-0000-4000-8000-000000000001")));
        for sql in [
            "SELECT count(*) FROM page_versions WHERE slug='handbuch' AND rev=1 AND scope='workspace' AND markdown LIKE '%make all'",
            "SELECT count(*) FROM page_versions WHERE slug='handbuch' AND rev=2 AND scope='private'",
            "SELECT count(*) FROM pages WHERE slug='unlogged' AND markdown LIKE '%example\n~~~~\n\n[Attachment from v1]%'",
        ] {
            assert_eq!(count(&v2, sql).await, 1, "{sql}");
        }
    }).await;
}

#[tokio::test]
async fn rejecting_a_draft_does_not_close_a_shared_issue_attachment() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        let id: Id = sqlx::query_scalar("SELECT id FROM file")
            .fetch_one(&v1)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE task SET body='See [shot](/api/v1/files/'||$1::uuid||')' WHERE num IN (1,7)",
        )
        .bind(id)
        .execute(&v1)
        .await
        .unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
            .await
            .unwrap();
        assert!(report.applied, "{:?}", report.blockers);
        let core = Core::new(v2.clone(), None);
        let bob = files::connect(&v2, "bob", true).await;
        let issue = archives::call(&core, bob, "issue.get", json!({"ref":"Z-1"}))
            .await
            .unwrap();
        assert!(issue.to_string().contains(&id.to_string()));
        assert_eq!(old_files::read(&core, bob, id).await.unwrap().2, b"hello");
        let rejected = sqlx::query("UPDATE proposals SET state='rejected' WHERE kind='draft'")
            .execute(&v2)
            .await
            .unwrap();
        assert_eq!(rejected.rows_affected(), 1);
        assert_eq!(old_files::read(&core, bob, id).await.unwrap().2, b"hello");
    })
    .await;
}

#[tokio::test]
async fn files_follow_the_original_text_and_its_readers_only() {
    between_databases(file_readers).await;
}

async fn file_readers(source: String, target: String) {
    let (v1, v2) = seeded(&source, &target).await;
    file_references(&v1).await;
    sqlx::raw_sql("
            INSERT INTO file(id,name,mime,size,data,created_by)
                SELECT md5(n)::uuid,n,'text/plain',5,'hello',a.id FROM actor a,
                unnest('{doc,task,comment,history,draft,orphan,deleted,entry,both,restricted}'::text[]) n WHERE a.handle='ada';
            UPDATE file SET deleted_at=now() WHERE name='deleted';
            INSERT INTO ours_file_ref SELECT md5('doc')::uuid,'doc',id FROM doc WHERE draft;
            INSERT INTO ours_file_ref SELECT md5('task')::uuid,'task',id FROM task WHERE num=1;
            INSERT INTO ours_file_ref SELECT md5('comment')::uuid,'comment',id FROM comment WHERE body='Looks good';
            INSERT INTO ours_file_ref SELECT md5('entry')::uuid,'doc_entry',id FROM doc_entry WHERE text='Port is 2';
            INSERT INTO ours_file_ref SELECT md5('deleted')::uuid,'doc',id FROM doc WHERE NOT draft;
            INSERT INTO ours_file_ref SELECT md5('orphan')::uuid,'event',gen_random_uuid();
            UPDATE doc_version SET body_md='[Earlier](/api/v1/files/'||md5('history')::uuid||')';
            UPDATE task SET body='Decide' WHERE status='draft';
            INSERT INTO ours_file_ref SELECT md5('both')::uuid,'task',id FROM task WHERE num IN (1,7);
            INSERT INTO ours_file_ref SELECT md5(n)::uuid,'task',id FROM task,unnest('{entry,comment}'::text[]) n WHERE num=7;
            INSERT INTO ours_file_ref SELECT md5('restricted')::uuid,'task',id FROM task WHERE num=2;
            UPDATE file SET owner_only=true WHERE name='restricted';
            UPDATE comment SET body='[Read](/api/v1/files/'||md5('draft')::uuid||')' WHERE body='About the draft';
        ").execute(&v1).await.unwrap();
    let run = async || {
        migrate_v1(&source, Some(&v2), false, Some(KEK), None)
            .await
            .unwrap()
    };
    let first = run().await;
    assert!(first.applied, "{:?}", first.blockers);
    let core = Core::new(v2.clone(), None);
    let ada = files::connect(&v2, "ada", true).await;
    let bob = files::connect(&v2, "bob", true).await;
    let agent = files::connect(&v2, "ada-agent", false).await;
    let delegate = files::connect(&v2, "ada-agent", true).await;
    for (name, readers) in [
        ("doc", vec![bob]),
        ("task", vec![ada, bob, agent, delegate]),
        ("comment", vec![ada, bob, agent, delegate]),
        ("entry", vec![ada, bob, agent, delegate]),
        ("draft", vec![ada, agent, delegate]),
        ("history", vec![ada]),
        ("restricted", vec![ada]),
        ("both", vec![ada, bob, agent, delegate]),
        ("orphan", vec![]),
        ("deleted", vec![]),
    ] {
        let id: Id = sqlx::query_scalar("SELECT id FROM files WHERE name=$1")
            .bind(name)
            .fetch_one(&v2)
            .await
            .unwrap();
        for who in [ada, bob, agent, delegate] {
            let found = old_files::read(&core, who, id).await;
            if readers.iter().any(|r| r.connection == who.connection) {
                assert_eq!(found.unwrap().2, b"hello", "{name}");
            } else {
                assert_eq!(found, Err(ErrorCode::NotFound), "{name}");
            }
        }
    }
    sqlx::raw_sql(
        "UPDATE pages SET markdown='/api/v1/files/'||md5('draft')::uuid WHERE slug='handbuch';
            UPDATE comments SET body='Removed' WHERE body LIKE 'Looks good%';
            UPDATE proposals SET archived_at=now() WHERE kind='draft';
            UPDATE pages SET owner_id=(SELECT id FROM actors WHERE handle='bob') WHERE slug='handbuch'",
    )
    .execute(&v2)
    .await
    .unwrap();
    let again = run().await;
    assert!(again.applied && again.tables.values().all(|t| t.imported == 0));
    for name in ["draft", "comment", "history"] {
        let id: Id = sqlx::query_scalar("SELECT id FROM files WHERE name=$1")
            .bind(name)
            .fetch_one(&v2)
            .await
            .unwrap();
        assert_eq!(
            old_files::read(&core, bob, id).await,
            Err(ErrorCode::NotFound)
        );
    }
    let both: Id = sqlx::query_scalar("SELECT id FROM files WHERE name='both'")
        .fetch_one(&v2)
        .await
        .unwrap();
    assert_eq!(old_files::read(&core, bob, both).await.unwrap().2, b"hello");
}
