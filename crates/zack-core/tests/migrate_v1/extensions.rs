use super::{KEK, between_databases, count, migrate_v1, migrate_v1_contacts, seeded};
use sqlx::PgPool;

async fn setup(v1: &PgPool) {
    sqlx::raw_sql("
        CREATE TABLE ours_group(id uuid, name text);
        CREATE TABLE ours_group_member(group_id uuid, actor_id uuid);
        CREATE TABLE ours_group_project(group_id uuid, project_id uuid, level text);
        CREATE TABLE ours_agent_set(agent_id uuid);
        CREATE TABLE ours_agent_project(agent_id uuid, project_id uuid, level text);
        CREATE TABLE ours_token_limit(token_id uuid);
        INSERT INTO actor(id,kind,handle,name) VALUES ('10000000-0000-4000-8000-000000000005','human','eve','Eve');
        UPDATE project SET parent_id='20000000-0000-4000-8000-000000000002' WHERE slug='app';
        UPDATE doc SET project_id='20000000-0000-4000-8000-000000000001' WHERE slug='handbuch';
        INSERT INTO ours_group VALUES ('00000000-0000-4000-8000-000000000005','Everyone'),
            ('60000000-0000-4000-8000-000000000001','Readers');
        INSERT INTO ours_group_member SELECT g.id,a.id FROM ours_group g, actor a WHERE g.name='Readers' AND a.handle='bob';
        INSERT INTO ours_group_project SELECT g.id,p.id,'view' FROM ours_group g, project p
            WHERE (g.name='Everyone' AND p.slug='firma') OR (g.name='Readers' AND p.slug='app');
        INSERT INTO ours_agent_set SELECT id FROM actor WHERE handle='ada-agent';
    ").execute(v1).await.unwrap();
}

#[tokio::test]
async fn a_child_override_and_an_agents_own_limits_each_stop_the_whole_import() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        setup(&v1).await;
        // Ada owns both projects. Bob alone is in Readers. Eve and the owner's
        // agent cannot read the child. Its own settings replace the parent grant.
        for dry in [true, false] {
            let report = migrate_v1(&source, Some(&v2), dry, Some(KEK), None).await.unwrap();
            assert!(!report.applied);
            assert!(!report.blockers.iter().any(|s| s.contains("restricted project audience")));
            let child = report.blockers.iter().find(|s| s.starts_with("project 20000000-0000-4000-8000-000000000001:")).unwrap();
            assert!(child.contains("person 10000000-0000-4000-8000-000000000002 from view to edit"), "{child}");
            assert!(child.contains("person 10000000-0000-4000-8000-000000000005 from none to edit"), "{child}");
            assert!(child.contains("agent 10000000-0000-4000-8000-000000000003 from none to edit"), "{child}");
            assert!(!report.blockers.join(" ").contains("Doing"));
        }
        assert!(!migrate_v1_contacts(&source, Some(&v2), false).await.unwrap().applied);
        sqlx::query("DELETE FROM ours_group_project WHERE project_id IN (SELECT id FROM project WHERE slug='app')")
            .execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert!(!report.applied);
        assert!(report.blockers.iter().any(|s| s.contains("person 10000000-0000-4000-8000-000000000005 from view to edit")));
        sqlx::raw_sql("UPDATE ours_group_project SET level='edit';
            INSERT INTO ours_agent_project SELECT agent_id,id,'view' FROM ours_agent_set,project WHERE slug='firma';
            INSERT INTO ours_agent_project SELECT agent_id,id,'edit' FROM ours_agent_set,project WHERE slug='app'")
            .execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), true, Some(KEK), None).await.unwrap();
        let view = "agent 10000000-0000-4000-8000-000000000003 from view to edit";
        assert!(report.blockers.iter().any(|s| s.contains("20000000-0000-4000-8000-000000000002") && s.contains(view)));
        assert!(!report.blockers.iter().any(|s| s.contains("20000000-0000-4000-8000-000000000001")));
        sqlx::query("UPDATE ours_agent_project SET level='edit'").execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert_eq!(report.blockers, [format!("outside projects: {view}")]);
        assert!(!report.applied);
        assert_eq!(count(&v2, "SELECT count(*) FROM workspaces").await, 0);

        sqlx::raw_sql("DELETE FROM ours_agent_project; DELETE FROM ours_agent_set")
            .execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert!(report.applied, "{:?}",report.blockers);
        for (actor, expected) in [("ada",2_i64),("bob",0),("eve",0),("ada-agent",0)] {
            let mut tx = v2.begin().await.unwrap();
            sqlx::query("SELECT set_config('zack.workspace_id',workspace_id::text,true),set_config('zack.actor_id',id::text,true) FROM actors WHERE handle=$1")
                .bind(actor).execute(&mut *tx).await.unwrap();
            sqlx::query("SET LOCAL ROLE zack_runtime").execute(&mut *tx).await.unwrap();
            let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM legacy_records WHERE source_table='ours_group'")
                .fetch_one(&mut *tx).await.unwrap();
            assert_eq!(seen,expected,"{actor}");
        }
    }).await;
}

#[tokio::test]
async fn restricted_projects_warn_when_every_enabled_actor_already_can_edit() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        setup(&v1).await;
        sqlx::raw_sql("UPDATE actor SET disabled_at=now() WHERE handle IN ('bob','eve');
            DELETE FROM ours_agent_set")
            .execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), true, Some(KEK), None).await.unwrap();
        assert!(report.blockers.is_empty(), "{:?}", report.blockers);
        for suffix in ["1", "2"] {
            assert!(report.notes.keys().any(|s| s.contains(&format!("project 20000000-0000-4000-8000-00000000000{suffix}")) && s.contains("People invited later")));
        }

        // Bob's agent inherits the best of his groups, capped by his own rights.
        sqlx::raw_sql("UPDATE actor SET disabled_at=NULL WHERE handle='bob';
            UPDATE actor SET owner_id=(SELECT id FROM actor WHERE handle='bob') WHERE kind='agent';
            UPDATE ours_group_project SET level='admin' WHERE group_id IN (SELECT id FROM ours_group WHERE name='Readers');
            INSERT INTO ours_group_project SELECT id,'20000000-0000-4000-8000-000000000002','edit'
                FROM ours_group WHERE name='Readers';
            INSERT INTO actor(kind,handle,name,owner_id,disabled_at)
                SELECT 'agent','paused','Paused',id,now() FROM actor WHERE handle='bob';
            INSERT INTO ours_agent_set SELECT id FROM actor WHERE handle='paused'")
            .execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert!(report.applied, "{:?}",report.blockers);
    }).await;
}

#[tokio::test]
async fn old_numbers_moves_and_renames_keep_the_same_target() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        setup(&v1).await;
        sqlx::raw_sql("
            DELETE FROM ours_agent_set;
            UPDATE ours_group_project SET level='edit';
            DELETE FROM ours_group_project WHERE project_id IN (SELECT id FROM project WHERE slug='app');
            CREATE TABLE ours_task_number(project_id uuid,task_id uuid,number int);
            CREATE TABLE ours_project_prefix(id uuid,project_id uuid,prefix text);
            INSERT INTO ours_project_prefix VALUES
                (gen_random_uuid(),'20000000-0000-4000-8000-000000000002','ALPHA');
            CREATE TABLE ours_prefix_claim(prefix text,project_id uuid);
            INSERT INTO ours_prefix_claim VALUES
                ('ALPHA','20000000-0000-4000-8000-000000000002'),
                ('FIRST','20000000-0000-4000-8000-000000000002'),
                ('BETA','20000000-0000-4000-8000-000000000001');
            INSERT INTO ours_task_number VALUES
                ('20000000-0000-4000-8000-000000000002','30000000-0000-4000-8000-000000000001',12),
                ('20000000-0000-4000-8000-000000000001','30000000-0000-4000-8000-000000000001',3),
                ('20000000-0000-4000-8000-000000000001','30000000-0000-4000-8000-000000000005',4),
                ('20000000-0000-4000-8000-000000000001','30000000-0000-4000-8000-000000000009',5);
        ").execute(&v1).await.unwrap();
        sqlx::query("UPDATE ours_prefix_claim SET prefix='ZCK' WHERE prefix='FIRST'")
            .execute(&v1).await.unwrap();
        let blocked = migrate_v1(&source, Some(&v2), true, Some(KEK), None).await.unwrap();
        assert!(blocked.blockers.iter().any(|s| s.contains("reserved issue prefixes")));
        sqlx::query("UPDATE ours_prefix_claim SET prefix='FIRST' WHERE prefix='ZCK'")
            .execute(&v1).await.unwrap();
        for run in 0..3 {
            let report = migrate_v1(&source, Some(&v2), run == 0, Some(KEK), None).await.unwrap();
            assert!(report.blockers.is_empty(), "{:?}",report.blockers);
            assert_eq!(report.applied, run > 0);
            let aliases = &report.tables["task#key"];
            assert_eq!(aliases.imported + aliases.unchanged,9);
            assert_eq!(aliases.unchanged, if run == 2 {9} else {0});
            if run == 0 {
                assert_eq!(count(&v2, "SELECT count(*) FROM migration_map").await, 0);
            }
        }
        assert_eq!(count(&v2, "SELECT count(*) FROM projects WHERE prefix='ALPHA'").await, 1);
        assert_eq!(count(&v2, "SELECT count(*) FROM issue_aliases
            WHERE key IN ('ALPHA-12','FIRST-12','BETA-3')
            AND issue_id='30000000-0000-4000-8000-000000000001'").await, 3);
        // A draft and a deleted task still reserve their original numbers.
        assert_eq!(count(&v2, "SELECT count(*) FROM issue_aliases k
            WHERE (key,issue_id) IN (('BETA-4','30000000-0000-4000-8000-000000000005'),
                                     ('BETA-5','30000000-0000-4000-8000-000000000009'))
            AND NOT EXISTS(SELECT FROM issues i WHERE i.id=k.issue_id)").await, 2);
        assert_eq!(count(&v2,"SELECT count(*) FROM migration_map
            WHERE target_ref='issue:30000000-0000-4000-8000-000000000001'
            AND ((source_table='task#number' AND source_id='1')
            OR (source_table='task#key' AND source_id IN ('ALPHA-12','FIRST-12','BETA-3','Z-1')))").await,5);
        assert_eq!(count(&v2,"SELECT count(*) FROM migration_map WHERE source_table='task#key'
            AND source_id='BETA-4' AND target_ref LIKE 'proposal:%'").await,1);
        assert_eq!(count(&v2,"SELECT count(*) FROM migration_map WHERE source_id='BETA-5'").await,0);
        assert_eq!(count(&v2,"SELECT count(*) FROM legacy_records WHERE source_table='ours_task_number'").await,4);

        // Both installations have since given out the next number.
        sqlx::query("UPDATE issues SET project_id='20000000-0000-4000-8000-000000000002' WHERE number=4")
            .execute(&v2).await.unwrap();
        sqlx::query("INSERT INTO ours_task_number VALUES
            ('20000000-0000-4000-8000-000000000002','30000000-0000-4000-8000-000000000021',13)")
            .execute(&v1).await.unwrap();
        for dry in [true, false] {
            let result = migrate_v1(&source,Some(&v2),dry,Some(KEK),None).await.unwrap();
            assert!(!result.applied);
            assert!(result.blockers.iter().any(|b|b.contains("project 20000000-0000-4000-8000-000000000002: number 13")), "{:?}",result.blockers);
        }
        assert_eq!(count(&v2,"SELECT count(*) FROM issue_aliases a JOIN issues i ON i.id=a.issue_id
            WHERE i.number=4 AND a.key='ALPHA-13'").await,1);
    }).await;
}

async fn shared(v1: &PgPool) {
    setup(v1).await;
    sqlx::raw_sql("DELETE FROM ours_agent_set;
        DELETE FROM ours_group_project WHERE project_id IN (SELECT id FROM project WHERE slug='app');
        UPDATE ours_group_project SET level='edit'")
        .execute(v1).await.unwrap();
}

#[tokio::test]
async fn a_deleted_projects_history_keeps_only_owners_in_its_audience() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        shared(&v1).await;
        sqlx::raw_sql("CREATE TABLE ours_deleted_project(id uuid, parent_id uuid);
            INSERT INTO ours_deleted_project VALUES
                ('20000000-0000-4000-8000-000000000008', NULL),
                ('20000000-0000-4000-8000-000000000009', '20000000-0000-4000-8000-000000000008');
            CREATE TABLE event(id uuid DEFAULT gen_random_uuid(), at timestamptz DEFAULT now(),
                created_at timestamptz DEFAULT now(), actor_id uuid, via text, op text, entity text,
                entity_id uuid, summary text, audience jsonb, reverts_id uuid, proposed boolean,
                changes jsonb, before jsonb, after jsonb, acl_projects uuid[]);
            INSERT INTO event(entity,entity_id,summary,audience,changes,acl_projects)
            SELECT 'project',id,'History', (SELECT jsonb_agg(id) FROM actor WHERE handle IN ('ada','bob')),
                '[]',array[linked] FROM (VALUES
                ('20000000-0000-4000-8000-000000000009'::uuid,'20000000-0000-4000-8000-000000000009'::uuid),
                ('20000000-0000-4000-8000-000000000001','20000000-0000-4000-8000-000000000009'),
                ('20000000-0000-4000-8000-000000000001','20000000-0000-4000-8000-000000000001')) e(id,linked)")
            .execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert!(report.applied, "{:?}",report.blockers);
        for (actor, expected) in [("ada",3_i64),("bob",1)] {
            let mut tx = v2.begin().await.unwrap();
            sqlx::query("SELECT set_config('zack.workspace_id',workspace_id::text,true),set_config('zack.actor_id',id::text,true) FROM actors WHERE handle=$1")
                .bind(actor).execute(&mut *tx).await.unwrap();
            sqlx::query("SET LOCAL ROLE zack_runtime").execute(&mut *tx).await.unwrap();
            let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM legacy_records WHERE source_table='event'")
                .fetch_one(&mut *tx).await.unwrap();
            assert_eq!(seen,expected,"{actor}");
        }
    }).await;
}

#[tokio::test]
async fn first_vault_use_does_not_start_another_workspace() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        shared(&v1).await;
        sqlx::raw_sql("DELETE FROM key_version; DELETE FROM key_workspace")
            .execute(&v1)
            .await
            .unwrap();
        let first = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
            .await
            .unwrap();
        assert!(first.applied, "{:?}", first.blockers);
        sqlx::query("INSERT INTO key_workspace DEFAULT VALUES")
            .execute(&v1)
            .await
            .unwrap();
        for dry in [true, false] {
            let report = migrate_v1(&source, Some(&v2), dry, Some(KEK), None)
                .await
                .unwrap();
            assert_ne!(first.workspace, report.workspace);
            assert!(
                report
                    .blockers
                    .iter()
                    .any(|s| s.contains("vault") && s.contains(&first.workspace.to_string())),
                "{:?}",
                report.blockers
            );
            assert!(!report.applied);
        }
        assert_eq!(count(&v2, "SELECT count(*) FROM workspaces").await, 1);
    })
    .await;
}

#[tokio::test]
async fn omitted_drafts_name_their_targets_without_the_text() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        shared(&v1).await;
        sqlx::raw_sql("CREATE TABLE ours_text_draft(id uuid DEFAULT gen_random_uuid(),kind text,doc_id uuid,task_id uuid,body text);
            INSERT INTO ours_text_draft(kind,doc_id,task_id,body) VALUES
                ('page','40000000-0000-4000-8000-000000000001',NULL,'unpublished words'),
                ('task',NULL,'30000000-0000-4000-8000-000000000002','unpublished words')")
            .execute(&v1).await.unwrap();
        for dry in [true,false] {
            let report = migrate_v1(&source, Some(&v2), dry, Some(KEK), None).await.unwrap();
            assert!(report.blockers.is_empty(), "{:?}", report.blockers);
            assert_eq!(report.applied, !dry);
            assert_eq!(report.excluded["ours_text_draft"],2);
            for target in ["page 40000000-0000-4000-8000-000000000001","task 30000000-0000-4000-8000-000000000002"] {
                assert!(report.notes.keys().any(|s| s.contains("unpublished draft") && s.contains(target)));
            }
            assert!(!format!("{report:?}").contains("unpublished words"));
        }
    }).await;
}

#[tokio::test]
async fn blockers_count_records_once_per_project() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        setup(&v1).await;
        sqlx::raw_sql(
            "DELETE FROM ours_agent_set;
            UPDATE task SET project_id='20000000-0000-4000-8000-000000000001' WHERE num IN (2,7)",
        )
        .execute(&v1)
        .await
        .unwrap();
        let report = migrate_v1(&source, Some(&v2), true, Some(KEK), None)
            .await
            .unwrap();
        assert_eq!(report.blockers.len(), 2, "{:?}", report.blockers);
        assert!(report.blockers[0].contains("3 tasks, 1 page, 2 comments"));
        assert!(report.blockers[1].contains("0 tasks, 0 pages, 0 comments"));
    })
    .await;
}

async fn invite_after_import(source: &str, target: &str) -> (PgPool, PgPool) {
    let (v1, v2) = seeded(source, target).await;
    setup(&v1).await;
    sqlx::raw_sql("UPDATE actor SET disabled_at=now() WHERE handle IN ('bob','eve');
        DELETE FROM ours_agent_set;
        UPDATE ours_group_project SET level='edit' WHERE group_id IN (SELECT id FROM ours_group WHERE name='Readers')")
        .execute(&v1).await.unwrap();
    let first = migrate_v1(source, Some(&v2), false, Some(KEK), None)
        .await
        .unwrap();
    assert!(first.applied, "{:?}", first.blockers);
    sqlx::raw_sql("UPDATE actors SET enabled=true WHERE handle='bob';
        INSERT INTO actors(workspace_id,id,name,handle,kind,role,enabled)
        SELECT id,'10000000-0000-4000-8000-000000000077','Fay','fay','human','member',true FROM workspaces;
        INSERT INTO actors(workspace_id,id,name,handle,kind,owner_id)
        SELECT workspace_id,'10000000-0000-4000-8000-000000000078','Helper','helper','agent',id FROM actors WHERE handle='fay';
        INSERT INTO actors(workspace_id,id,name,handle,kind,role)
        SELECT id,'10000000-0000-4000-8000-000000000079','Lee','lee','human','owner' FROM workspaces;
        INSERT INTO actors(workspace_id,id,name,handle,kind,owner_id)
        SELECT workspace_id,'10000000-0000-4000-8000-000000000080','Assistant','assistant','agent',id FROM actors WHERE handle='lee'")
        .execute(&v2).await.unwrap();
    (v1, v2)
}

#[tokio::test]
async fn repeat_checks_new_project_rows_for_people_enabled_only_in_v2() {
    between_databases(|source, target| async move {
        let (v1, v2) = invite_after_import(&source, &target).await;
        let repeat = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert!(repeat.applied, "{:?}", repeat.blockers);
        sqlx::raw_sql("INSERT INTO project(id,slug,name,tier) VALUES ('20000000-0000-4000-8000-000000000077','closed','Closed plans','firma');
            INSERT INTO task(id,num,title,body,project_id,priority,status,creator_id)
            SELECT '30000000-0000-4000-8000-000000000077',77,'Hidden task','','20000000-0000-4000-8000-000000000077','mid','doing',id FROM actor WHERE handle='ada'")
            .execute(&v1).await.unwrap();
        for dry in [true, false] {
            let report = migrate_v1(&source, Some(&v2), dry, Some(KEK), None).await.unwrap();
            assert!(!report.applied);
            assert_eq!(report.blockers.len(), 1, "{:?}", report.blockers);
            let line = &report.blockers[0];
            assert!(line.contains("project 20000000-0000-4000-8000-000000000077: 1 task"));
            assert!(line.contains("person 10000000-0000-4000-8000-000000000002 from none to edit"));
            assert!(line.contains("person 10000000-0000-4000-8000-000000000077 from none to edit"));
            assert!(line.contains("agent 10000000-0000-4000-8000-000000000078 from none to edit"));
            assert!(!line.contains("000000000079") && !line.contains("000000000080"));
        }
        assert_eq!(count(&v2, "SELECT count(*) FROM issues WHERE number=77").await, 0);
    }).await;
}

#[tokio::test]
async fn contacts_check_people_enabled_only_in_v2_even_with_old_group_membership() {
    between_databases(|source, target| async move {
        let (v1, v2) = invite_after_import(&source, &target).await;
        sqlx::raw_sql("INSERT INTO crm_contact(id,project_id,name,stage) VALUES
            ('60000000-0000-4000-8000-000000000077','20000000-0000-4000-8000-000000000001','New client','lead')")
            .execute(&v1).await.unwrap();
        for dry in [true, false] {
            let report = migrate_v1_contacts(&source, Some(&v2), dry).await.unwrap();
            assert!(!report.applied);
            assert_eq!(report.blockers.len(), 1, "{:?}", report.blockers);
            assert!(report.blockers[0].contains("person 10000000-0000-4000-8000-000000000002 from none to edit"));
        }
        assert_eq!(count(&v2, "SELECT count(*) FROM contacts WHERE name='New client'").await, 0);
        sqlx::query("INSERT INTO ours_group_project SELECT id,'20000000-0000-4000-8000-000000000001','edit' FROM ours_group WHERE name='Everyone'")
            .execute(&v1).await.unwrap();
        let allowed = migrate_v1_contacts(&source, Some(&v2), false).await.unwrap();
        assert!(allowed.applied, "{:?}", allowed.blockers);
    }).await;
}

#[tokio::test]
async fn project_settings_warning_counts_people_only_once_and_does_not_block() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        shared(&v1).await;
        let warning = "Members with Edit in v1 can rename and archive projects in v2";
        sqlx::query("UPDATE actor SET disabled_at=now() WHERE handle IN ('bob','eve')")
            .execute(&v1)
            .await
            .unwrap();
        let solo = migrate_v1(&source, Some(&v2), true, Some(KEK), None)
            .await
            .unwrap();
        assert!(!solo.notes.contains_key(warning));
        sqlx::query("UPDATE actor SET disabled_at=NULL WHERE handle='bob'")
            .execute(&v1)
            .await
            .unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
            .await
            .unwrap();
        assert!(report.applied, "{:?}", report.blockers);
        assert_eq!(report.notes.get(warning), Some(&1));
    })
    .await;
}

#[tokio::test]
async fn only_an_explicit_choice_to_keep_tasks_crosses_over_once() {
    for never in [None, Some(false), Some(true)] {
        between_databases(move |source, target| async move {
            let (v1, v2) = seeded(&source, &target).await;
            if let Some(keep) = never {
                sqlx::query("CREATE TABLE ours_task_expiry(id uuid PRIMARY KEY, never boolean NOT NULL)")
                    .execute(&v1)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO ours_task_expiry VALUES(gen_random_uuid(),$1)")
                    .bind(keep)
                    .execute(&v1)
                    .await
                    .unwrap();
            }
            let import = async |dry| migrate_v1(&source, Some(&v2), dry, Some(KEK), None).await.unwrap();
            let preview = import(true).await;
            assert!(preview.blockers.is_empty(), "{:?}", preview.blockers);
            let keep = never == Some(true);
            assert_eq!(preview.tables.get("ours_task_expiry").is_some_and(|t| t.imported == 1), keep);
            let setting = "SELECT count(*) FROM workspace_parts WHERE 'expiry'=ANY(off)";
            assert_eq!(count(&v2, setting).await, 0);
            let done = import(false).await;
            assert!(done.applied, "{:?}", done.blockers);
            assert_eq!(count(&v2, setting).await, i64::from(keep));
            let stays = "SELECT count(*) FROM issues WHERE status='backlog' AND expires_at='9999-12-31T23:59:59Z'";
            assert_eq!(count(&v2, stays).await, i64::from(keep));
            // Give the person the opposite choice. A repeat must leave it alone.
            let mut tx = v2.begin().await.unwrap();
            zack_core::parts::switch(&mut tx, done.workspace, zack_proto::parts::Part::Expiry, keep)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            let again = import(false).await;
            assert!(again.applied, "{:?}", again.blockers);
            assert_eq!(count(&v2, setting).await, i64::from(!keep));
            assert_eq!(count(&v2, stays).await, i64::from(!keep));
            assert_eq!(count(&v2, "SELECT count(*) FROM proposals WHERE kind='draft' AND expires_at IS NULL").await, 1);
        }).await;
    }
}
