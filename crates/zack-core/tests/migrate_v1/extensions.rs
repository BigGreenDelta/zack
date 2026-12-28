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
            for (kind, id) in [
                ("project", "20000000-0000-4000-8000-000000000001"),
                ("task", "30000000-0000-4000-8000-000000000001"),
                ("comment", "32000000-0000-4000-8000-000000000001"),
                ("doc", "40000000-0000-4000-8000-000000000001"),
            ] {
                assert!(report.blockers.iter().any(|s| s.starts_with(&format!("{kind} {id}:"))));
            }
            assert!(report.blockers.iter().any(|s| s.contains("Everyone")));
            assert!(!report.blockers.join(" ").contains("Doing"));
        }
        assert!(!migrate_v1_contacts(&source, Some(&v2), false).await.unwrap().applied);
        sqlx::query("DELETE FROM ours_group_project WHERE project_id IN (SELECT id FROM project WHERE slug='app')")
            .execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert!(!report.applied);
        assert!(report.blockers.iter().any(|s| s.contains("limited agent")));
        assert_eq!(count(&v2, "SELECT count(*) FROM workspaces").await, 0);

        // The invented shared workspace now has matching inherited access for all four.
        sqlx::query("INSERT INTO ours_agent_project SELECT agent_id,id,'view' FROM ours_agent_set,project WHERE slug='firma'")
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
