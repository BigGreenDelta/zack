//! What v2 keeps in another shape than v1, and the archive: with a new import, and added later to a
//! workspace that the first released importer brought over.
use serde_json::{Value, json};
use sqlx::PgPool;
use std::path::Path;
use std::time::Duration;
use tokio::time::Instant;
use zack_core::migrate_v1::rest::{Kind, RestReport, migrate_v1_rest};
use zack_core::{Core, Envelope, Output, Principal, migrate_v1::migrate_v1};
use zack_proto::{Id, operation};

const KEK: [u8; 32] = [1; 32];
const HANDBUCH: &str = "40000000-0000-4000-8000-000000000001";
const PLAN: &str = "40000000-0000-4000-8000-000000000003";
const UNLOGGED: &str = "page:40000000-0000-4000-8000-000000000004";
const ARCHIVE: &str = include_str!("../../../migrations/0025_legacy_records.sql");
const REPAIR: &str = include_str!("../../../migrations/0009_import_audience.sql");

/// A v1 database and an empty v2, both gone again when the test ends, also when it fails.
async fn between_databases<F: Future<Output = ()> + Send + 'static>(test: impl FnOnce(World) -> F) {
    let base = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://zack:zack@127.0.0.1:54517/zack_v2".into());
    let base = base.rsplit_once('/').unwrap().0.to_owned();
    let server = PgPool::connect(&format!("{base}/postgres")).await.unwrap();
    let names = ["v1", "v2"].map(|n| format!("zack_test_rest_{n}_{}", Id::new_v4().simple()));
    for name in &names {
        run(&server, &format!("CREATE DATABASE {name}")).await;
    }
    let [source, target] = names.clone().map(|n| format!("{base}/{n}"));
    let world = World {
        v1: PgPool::connect(&source).await.unwrap(),
        v2: PgPool::connect(&target).await.unwrap(),
        source,
    };
    for sql in [
        include_str!("fixtures/v1_schema.sql"),
        include_str!("fixtures/v1_seed.sql"),
        include_str!("fixtures/v1_history.sql"),
    ] {
        run(&world.v1, sql).await;
    }
    let files = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    zack_core::run_migrations(&world.v2, &files).await.unwrap();
    let result = tokio::spawn(test(world)).await;
    for name in &names {
        run(&server, &format!("DROP DATABASE {name} WITH (FORCE)")).await;
    }
    result.unwrap();
}
struct World {
    v1: PgPool,
    v2: PgPool,
    source: String,
}
impl World {
    async fn import(&self) -> Value {
        let report = migrate_v1(&self.source, Some(&self.v2), false, Some(KEK), None)
            .await
            .unwrap();
        assert_eq!(report.blockers, Vec::<String>::new());
        assert!(report.applied);
        json!(report)
    }
    /// The first released import, and the migration after it.
    async fn earlier(&self) {
        self.import().await;
        as_first_released(&self.v2).await;
        run(&self.v2, &format!("BEGIN;{REPAIR};COMMIT;")).await;
    }
    async fn rest(&self, dry: bool) -> Value {
        json!(migrate_v1_rest(&self.source, &self.v2, dry).await.unwrap())
    }
    /// Everything of the first import and of the repair, one after the other in the same place.
    async fn both(&self) -> [Vec<String>; 2] {
        self.import().await;
        let fresh = self.shared().await;
        as_first_released(&self.v2).await;
        run(&self.v2, &format!("BEGIN;{REPAIR};COMMIT;")).await;
        assert_eq!(self.rest(false).await["applied"], true);
        [fresh, self.shared().await]
    }
    /// Texts, names and facts of the agent's page that other people read.
    async fn shared(&self) -> Vec<String> {
        let mut all: Vec<_> = plan(&self.v2)
            .await
            .into_iter()
            .filter(|(_, scope, _)| scope == "workspace")
            .map(|(what, ..)| what)
            .collect();
        all.dedup();
        all
    }
    /// What somebody reads in the archive, as the server would ask for it.
    async fn archive(&self, who: &str, filter: &str) -> i64 {
        let mut runtime = self.v2.acquire().await.unwrap();
        sqlx::query("SELECT set_config('zack.workspace_id',workspace_id::text,false),set_config('zack.actor_id',id::text,false) FROM actors WHERE handle=$1")
            .bind(who)
            .execute(&mut *runtime)
            .await
            .unwrap();
        sqlx::query("SET ROLE zack_runtime")
            .execute(&mut *runtime)
            .await
            .unwrap();
        let rows = sqlx::query_scalar(&format!(
            "SELECT count(*) FROM legacy_records WHERE {filter}"
        ))
        .fetch_one(&mut *runtime)
        .await
        .unwrap();
        sqlx::query("RESET ROLE")
            .execute(&mut *runtime)
            .await
            .unwrap();
        rows
    }
}
/// What other people read of the agent's page: what it says today, and when it was last confirmed.
const PUBLIC: [&str; 3] = [
    "Final text",
    "plan",
    "Verified on 2025-01-09, to be checked again every 30 days. Carried over from Zack v1.",
];

#[tokio::test]
async fn what_v1_had_beyond_the_import_follows() {
    between_databases(follows).await;
}

#[tokio::test]
async fn a_log_with_gaps_publishes_nothing() {
    between_databases(async |w: World| {
        run(
            &w.v1,
            "DELETE FROM event WHERE at<'2025-01-06Z' AND entity='doc'",
        )
        .await;
        assert_eq!(w.both().await, [PUBLIC, PUBLIC]);
    })
    .await;
}

#[tokio::test]
async fn texts_from_the_moment_of_publication_stay_private() {
    between_databases(async |w: World| {
        run(
            &w.v1,
            "UPDATE doc_version SET at='2025-01-04Z' WHERE body_md IN ('First sketch','Text at release');
             UPDATE doc_entry SET created_at='2025-01-04Z' WHERE text='Rough idea';
             UPDATE event SET at='2025-01-04Z',created_at='2025-01-04Z' WHERE summary='Page renamed';
             UPDATE event SET created_at='2025-01-04 00:00:00.01Z' WHERE summary='Page published'",
        )
        .await;
        assert_eq!(w.both().await, [PUBLIC, PUBLIC]);
    })
    .await;
}

#[tokio::test]
async fn neither_a_human_author_nor_a_late_fact_proves_that_a_page_was_public() {
    between_databases(async |w: World| {
        run(
            &w.v1,
            "DELETE FROM event WHERE entity='doc';
             UPDATE doc SET created_by=owner_id,body_md=E'Final text\n\nSaid here\n\nSource: chat',
                agent_notes=NULL WHERE slug='plan';
             UPDATE doc_version SET actor_id='10000000-0000-4000-8000-000000000001' WHERE body_md='First sketch';
             UPDATE doc_version SET body_md=(SELECT body_md FROM doc WHERE slug='plan') WHERE body_md='Final text';
             UPDATE doc_entry SET created_at='2025-01-08 14:00Z' WHERE text='Agreed';
             INSERT INTO doc_entry(doc_id,at,kind,text,source,actor_id) VALUES
                ('40000000-0000-4000-8000-000000000003','2025-01-02Z','note','Said here','chat','10000000-0000-4000-8000-000000000003'),
                ('40000000-0000-4000-8000-000000000003','2025-01-02Z','note','Said','elsewhere','10000000-0000-4000-8000-000000000003')",
        )
        .await;
        // Only the fact that the page itself tells, with its source, is for everybody.
        let public = ["Final text", "plan", "Said here", PUBLIC[2]].map(str::to_owned);
        for found in w.both().await {
            let found: Vec<_> = found
                .iter()
                .map(|t| t.split('\n').next().unwrap().to_owned())
                .collect();
            assert_eq!(found, public);
        }
    })
    .await;
}

#[tokio::test]
async fn another_copy_of_v1_is_refused_whatever_is_missing() {
    between_databases(async |w: World| {
        w.earlier().await;
        let first = w.rest(true).await;
        assert_eq!(first["blockers"], json!([]));
        let again = w.rest(true).await;
        let before = everything(&w.v2).await;
        for (sql, blocks) in [
            ("DELETE FROM doc_version WHERE body_md='Final text'", "0 were never imported and 1 imported ones are missing"),
            ("DELETE FROM doc_version WHERE body_md='Text at release'", "and 2 imported ones are missing"),
            ("UPDATE key_version SET ciphertext='x'", "1 rows differ"),
            ("INSERT INTO project(slug,name,tier) VALUES('late','Late','firma')", "1 were never imported"),
        ] {
            run(&w.v1, sql).await;
            let report = w.rest(false).await;
            assert_eq!(report["applied"], false, "{sql}");
            let why = report["blockers"][0].as_str().unwrap_or_default();
            assert!(why.contains(blocks), "{sql}: {why}");
        }
        assert_eq!(everything(&w.v2).await, before);
        // The import never recorded a request, only the digest can tell.
        let known = w.rest(true).await;
        run(&w.v1, "UPDATE request SET owner_id='10000000-0000-4000-8000-000000000002' WHERE answered_at IS NULL").await;
        assert!(first["copy"]["rows"].as_u64().unwrap() > 0);
        assert_eq!(again["copy"], first["copy"]);
        assert_ne!(known["copy"], first["copy"]);
        assert_ne!(w.rest(true).await["copy"], known["copy"]);
    })
    .await;
}

#[tokio::test]
async fn a_suggestion_does_not_carry_a_private_page_out() {
    between_databases(async |w: World| {
        run(
            &w.v1,
            "INSERT INTO doc_suggestion(doc_id,author_id,recipient_id,title,base) VALUES
                ('40000000-0000-4000-8000-000000000002','10000000-0000-4000-8000-000000000003',
                 '10000000-0000-4000-8000-000000000002','Louder page','{\"title\":\"Quiet page\"}')",
        )
        .await;
        let private = "SELECT count(*) FROM proposals WHERE frozen_input::text LIKE '%For me only%'";
        let fresh = w.import().await;
        assert_eq!(count(&w.v2, private).await, 0);
        assert_eq!(fresh["rest"]["kinds"]["page suggestions"]["archive_only"]["the page is private"], 1);
        for who in ["ada", "ada-agent"] {
            let who = signed_in(&w.v2, who).await;
            let open = call(&w.v2, who, "proposal.list", json!({})).await;
            assert!(!open.to_string().contains("For me only"));
        }
        // Its owner finds it in the archive.
        let louder = "source_table='doc_suggestion' AND data->>'title'='Louder page'";
        assert_eq!(w.archive("bob", louder).await, 1);
        assert_eq!(w.archive("ada", louder).await, 0);

        // The same for a page that somebody made private since.
        as_first_released(&w.v2).await;
        run(&w.v2, &format!("BEGIN;{REPAIR};COMMIT;UPDATE pages SET scope='private' WHERE slug='handbuch'")).await;
        let later = w.rest(false).await;
        assert_eq!(later["applied"], true);
        assert_eq!(later["kinds"]["page suggestions"]["changed_in_v2"], 1);
        assert_eq!(count(&w.v2, "SELECT count(*) FROM proposals WHERE kind='suggestion'").await, 1);
        assert_eq!(count(&w.v2, private).await, 0);
    })
    .await;
}

#[tokio::test]
async fn the_archive_keeps_to_the_readers_v1_named() {
    between_databases(async |w: World| {
        run(
            &w.v1,
            "INSERT INTO event(at,actor_id,op,entity,entity_id,summary,changes,audience)
             SELECT '2025-02-07Z','10000000-0000-4000-8000-000000000001','meeting.process','source',id,'Heard '||name,
                jsonb_build_array(jsonb_build_object('entity','source','id',id,'after',jsonb_build_object('text','Heard '||name))),audience
             FROM (VALUES
                ('63000000-0000-4000-8000-000000000001'::uuid,'by nobody','[]'::jsonb),
                ('63000000-0000-4000-8000-000000000002','by a stranger','[\"10000000-0000-4000-8000-0000000000ff\"]'),
                ('63000000-0000-4000-8000-000000000003','by the one who left','[\"10000000-0000-4000-8000-000000000004\"]'),
                ('63000000-0000-4000-8000-000000000004','by an agent','[\"10000000-0000-4000-8000-000000000003\"]'),
                ('63000000-0000-4000-8000-000000000005','by nothing','null'),
                ('63000000-0000-4000-8000-000000000006','by one','[\"10000000-0000-4000-8000-000000000002\",\"10000000-0000-4000-8000-0000000000ff\"]'),
                ('63000000-0000-4000-8000-000000000007','by everybody',NULL)) e(id,name,audience);
             INSERT INTO request(requester_id,owner_id,question,deadline) VALUES
                ('10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000004','{\"question\":\"Still here?\"}','2025-01-02Z')",
        )
        .await;
        let report = w.import().await;
        let heard = "data->>'summary' LIKE 'Heard%'";
        assert_eq!(count(&w.v2, &format!("SELECT count(*) FROM legacy_records WHERE {heard}")).await, 2);
        assert_eq!(w.archive("ada", heard).await, 1);
        assert_eq!(w.archive("ada", "data->>'summary'='Heard by everybody'").await, 1);
        assert_eq!(w.archive("bob", heard).await, 1);
        assert_eq!(w.archive("bob", "data->>'summary'='Heard by one'").await, 1);
        assert_eq!(count(&w.v2, "SELECT count(*) FROM legacy_records WHERE data::text LIKE '%Still here?%'").await, 0);
        let left = &report["rest"]["not_possible"]["nobody who may read it is left"];
        assert_eq!((&left["event"], &left["request"]), (&json!(5), &json!(1)), "{left}");
    })
    .await;
}

#[tokio::test]
async fn the_archive_tells_nobody_else_about_a_page() {
    between_databases(async |w: World| {
        run(
            &w.v1,
            "UPDATE actor SET role='owner' WHERE handle='bob';
             UPDATE event SET changes=jsonb_set(changes,'{0,before,bodyMd}','\"Said before\"') WHERE summary='Page published';
             INSERT INTO event(at,actor_id,op,entity,entity_id,summary,changes) VALUES
                ('2025-02-09Z','10000000-0000-4000-8000-000000000001','project.update','project','20000000-0000-4000-8000-000000000001','With a page',
                 '[{\"entity\":\"doc\",\"id\":\"40000000-0000-4000-8000-000000000003\",\"after\":{\"draft\":false,\"bodyMd\":\"Said aside\"}}]'),
                ('2025-02-08Z','10000000-0000-4000-8000-000000000001','doc.merge','doc','40000000-0000-4000-8000-000000000003','Two owners',
                 '[{\"entity\":\"doc\",\"id\":\"40000000-0000-4000-8000-000000000003\",\"after\":{\"draft\":false}},
                   {\"entity\":\"doc_entry\",\"id\":\"42000000-0000-4000-8000-000000000001\",\"before\":{\"docId\":\"40000000-0000-4000-8000-000000000002\"},
                    \"after\":{\"docId\":\"40000000-0000-4000-8000-000000000003\"}}]')",
        )
        .await;
        let report = w.import().await;
        for text in ["working-name", "Said before", "shared-name", "Said aside"] {
            let found = format!("data::text LIKE '%{text}%'");
            assert!(w.archive("ada", &found).await > 0, "{text}");
            assert_eq!(w.archive("bob", &found).await, 0, "{text}");
        }
        // Nothing is split, so what concerns the pages of two people reaches neither.
        let both = "data->>'summary'='Two owners'";
        assert_eq!((w.archive("ada", both).await, w.archive("bob", both).await), (0, 0));
        assert_eq!(report["rest"]["not_possible"]["it holds private things of more than one person"]["event"], 1);
        assert!(w.archive("bob", "source_table='event' AND private_to IS NULL").await > 0);
    })
    .await;
}

#[tokio::test]
async fn people_who_left_and_pages_that_moved_in_v2_are_respected() {
    between_databases(async |w: World| {
        w.earlier().await;
        let ada = signed_in(&w.v2, "ada").await;
        let link = |to: &str| {
            json!({"from":format!("page:{PLAN}"),"to":to,"predicate":"part of","source_ref":format!("page:{PLAN}"),"remove":false,"expected":"0"})
        };
        call(&w.v2, ada, "graph.link", link(UNLOGGED)).await;
        assert!(w.rest(true).await["kinds"]["open requests"]["taken_over"] == 1);
        run(&w.v2, "UPDATE actors SET enabled=false,archived_at=now() WHERE handle='ada-agent'").await;
        let report = w.rest(false).await;
        assert_eq!(report["applied"], true);
        for (kind, found) in [("open requests", 1), ("page suggestions", 2), ("page hierarchy", 1)] {
            assert_eq!(report["kinds"][kind]["changed_in_v2"], found, "{kind}");
        }
        assert_eq!(count(&w.v2, "SELECT count(*) FROM requests").await, 0);
        assert_eq!(count(&w.v2, "SELECT count(*) FROM proposals WHERE kind='suggestion'").await, 0);
        let parents = "SELECT count(*) FROM memory_edges e JOIN memory_entities c ON c.id=e.from_id
            WHERE e.predicate='part of' AND e.archived_at IS NULL AND c.object_id='40000000-0000-4000-8000-000000000003'";
        assert_eq!(count(&w.v2, parents).await, 1);
        // What was asked is not lost.
        assert_eq!(w.archive("ada", "data::text LIKE '%Which port?%'").await, 1);
    })
    .await;
}

#[tokio::test]
async fn an_agent_with_another_person_behind_it_asks_nobody() {
    between_databases(async |w: World| {
        w.earlier().await;
        run(&w.v2, "UPDATE actors SET owner_id=(SELECT id FROM actors WHERE handle='bob') WHERE handle='ada-agent'").await;
        let report = w.rest(false).await;
        assert_eq!(report["kinds"]["open requests"]["changed_in_v2"], 1);
        assert_eq!(count(&w.v2, "SELECT count(*) FROM requests").await, 0);
    })
    .await;
}

#[tokio::test]
async fn the_migration_gives_up_when_somebody_holds_a_table() {
    between_databases(gives_up).await;
}
async fn gives_up(w: World) {
    run(&w.v2, "DROP TABLE legacy_records").await;
    let mut busy = w.v2.begin().await.unwrap();
    sqlx::query("LOCK TABLE pages IN ACCESS SHARE MODE")
        .execute(&mut *busy)
        .await
        .unwrap();
    for sql in [REPAIR.to_owned(), ARCHIVE.to_owned()] {
        if sql.contains("legacy_records") {
            sqlx::query("LOCK TABLE actors IN ROW EXCLUSIVE MODE")
                .execute(&mut *busy)
                .await
                .unwrap();
        }
        let sql = format!("ROLLBACK;BEGIN;{sql};COMMIT;");
        let run = sqlx::raw_sql(&sql).execute(&w.v2);
        let gave_up = tokio::time::timeout(Duration::from_secs(30), run)
            .await
            .expect("it queues in front of the running server")
            .unwrap_err();
        let code = gave_up.as_database_error().and_then(|e| e.code());
        assert_eq!(code.as_deref(), Some("55P03"));
    }
}

async fn count(pool: &PgPool, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}
async fn run(pool: &PgPool, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}
/// Every row of every table.
async fn everything(pool: &PgPool) -> Vec<(String, Option<String>)> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema='public' AND table_type='BASE TABLE' ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut all = Vec::new();
    for table in tables {
        let rows = sqlx::query_scalar(&format!(
            "SELECT md5(string_agg(t::text,'|' ORDER BY t::text)) FROM \"{table}\" t"
        ))
        .fetch_one(pool)
        .await
        .unwrap();
        all.push((table, rows));
    }
    all
}
/// Old texts, names and facts of the page an agent began as a draft, with who may read them.
async fn plan(pool: &PgPool) -> Vec<(String, String, bool)> {
    sqlx::query_as(
        "SELECT markdown,scope,audience_verified FROM page_versions WHERE page_id=$1
         UNION ALL SELECT slug,scope,audience_verified FROM page_aliases WHERE page_id=$1
         UNION ALL SELECT split_part(text,E'\n',1),scope,audience_verified FROM memory_facts WHERE page_id=$1 AND source_ref IS NOT NULL
         ORDER BY 1",
    )
    .bind(PLAN.parse::<Id>().unwrap())
    .fetch_all(pool)
    .await
    .unwrap()
}
fn kind(report: &RestReport, name: &str) -> Kind {
    report.kinds[name].clone()
}
fn all_there(found: u64, never: &[&str]) -> Kind {
    Kind {
        found,
        taken_over: found - never.len() as u64,
        archive_only: never.iter().map(|r| ((*r).to_owned(), 1)).collect(),
        ..Kind::default()
    }
}
async fn signed_in(pool: &PgPool, handle: &str) -> Principal {
    let (workspace, actor): (Id, Id) =
        sqlx::query_as("SELECT workspace_id,id FROM actors WHERE handle=$1")
            .bind(handle)
            .fetch_one(pool)
            .await
            .unwrap();
    let connection = sqlx::query_scalar(
        "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'t','t','') RETURNING id",
    )
    .bind(workspace)
    .bind(actor)
    .fetch_one(pool)
    .await
    .unwrap();
    Principal {
        workspace,
        actor,
        connection,
        private: true,
    }
}
async fn call(pool: &PgPool, who: Principal, op: &str, input: Value) -> Value {
    let envelope = Envelope {
        input: operation(op)
            .unwrap()
            .parse(input.to_string().as_bytes(), true)
            .unwrap(),
        idempotency_key: Some(Id::new_v4().to_string()),
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    match Core::new(pool.clone(), None)
        .dispatch(who, envelope, deadline)
        .await
    {
        Ok(Output::Public(v)) => v,
        Ok(_) => panic!("{op}: unexpected secret"),
        Err(e) => panic!("{op}: {e:?}"),
    }
}

/// Turn a new import into what the first released importer left behind: nothing in another shape,
/// everything old readable like its page, and the current text as the last old version once more.
async fn as_first_released(pool: &PgPool) {
    run(
        pool,
        "BEGIN; SET LOCAL session_replication_role=replica;
         DELETE FROM comments c USING migration_map m WHERE m.source_table IN ('task#done','comment#resolved') AND m.target_ref='comment:'||c.id;
         DELETE FROM memory_facts f USING migration_map m WHERE m.source_table='doc#verified' AND m.target_ref LIKE '%:'||f.id;
         DELETE FROM memory_edges WHERE predicate='part of';
         DELETE FROM requests; DELETE FROM proposals WHERE kind='suggestion'; DELETE FROM legacy_records;
         CREATE TEMP TABLE gone ON COMMIT DROP AS SELECT e.id FROM memory_entities e
            WHERE (e.kind='comment' AND NOT EXISTS (SELECT FROM comments c WHERE c.id=e.object_id))
               OR (e.kind='fact' AND NOT EXISTS (SELECT FROM memory_facts f WHERE f.id=e.object_id));
         DELETE FROM search_documents WHERE entity_id IN (SELECT id FROM gone);
         DELETE FROM memory_edges WHERE from_id IN (SELECT id FROM gone) OR to_id IN (SELECT id FROM gone);
         DELETE FROM memory_entities WHERE id IN (SELECT id FROM gone);
         DELETE FROM migration_map WHERE source_table LIKE 'legacy:%' OR source_table IN
            ('task#done','comment#resolved','doc#verified','doc#parent','request','doc_suggestion');
         UPDATE page_versions v SET scope='workspace',audience_verified=true FROM pages p WHERE p.id=v.page_id AND p.scope='workspace';
         UPDATE page_aliases v SET scope='workspace',audience_verified=true FROM pages p WHERE p.id=v.page_id AND p.scope='workspace';
         UPDATE memory_facts v SET scope='workspace',audience_verified=true FROM pages p WHERE p.id=v.page_id AND p.scope='workspace';
         UPDATE memory_edges SET scope='workspace',owner_id=NULL,audience_verified=true WHERE predicate='wikilink' AND NOT audience_verified;
         UPDATE page_versions SET rev=4 WHERE page_id='40000000-0000-4000-8000-000000000003' AND rev=3;
         UPDATE pages SET rev=4 WHERE id='40000000-0000-4000-8000-000000000003';
         INSERT INTO page_versions(workspace_id,id,created_at,page_id,rev,title,slug,markdown,author_id,scope,owner_id,audience_verified)
            SELECT workspace_id,'41000000-0000-4000-8000-000000000013',created_at,page_id,3,title,slug,markdown,author_id,scope,owner_id,true
            FROM page_versions WHERE page_id='40000000-0000-4000-8000-000000000003' AND rev=4;
         INSERT INTO migration_map(workspace_id,source_instance,source_table,source_id,target_ref,digest)
            SELECT id,id::text,'doc_version','41000000-0000-4000-8000-000000000013','page:40000000-0000-4000-8000-000000000003','\\x00' FROM workspaces ON CONFLICT DO NOTHING;
         COMMIT;",
    )
    .await;
}

async fn follows(world: World) {
    let World { v1, v2, source } = world;
    let rest = async |dry: bool| migrate_v1_rest(&source, &v2, dry).await;
    let early = rest(false).await.unwrap_err();
    assert!(early.contains("never imported"), "{early}");

    // A new import brings everything at once.
    let fresh = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
        .await
        .unwrap();
    assert_eq!(fresh.blockers, Vec::<String>::new());
    assert!(fresh.applied);
    let archived = "the page was already archived in v1";
    for (name, expected) in [
        ("done dates", all_there(1, &[])),
        ("resolved marks", all_there(1, &[])),
        ("page hierarchy", all_there(3, &[archived])),
        ("verified dates", all_there(2, &[archived])),
        ("open requests", all_there(2, &["its deadline has passed"])),
        (
            "page suggestions",
            all_there(3, &["the page had already changed in v1"]),
        ),
    ] {
        assert_eq!(kind(&fresh.rest, name), expected, "{name}");
    }
    // What v2 has no field for is named, and the last old version is not a second current text.
    assert_eq!(
        fresh.notes["doc.verified_at has no field in v2, the archive keeps it"],
        2
    );
    assert_eq!(
        fresh.notes["last versions that are the current text of their page"],
        1
    );
    let seen = |rows: &[(&str, &str, bool)]| -> Vec<(String, String, bool)> {
        rows.iter()
            .map(|(what, scope, sure)| ((*what).to_owned(), (*scope).to_owned(), *sure))
            .collect()
    };
    assert_eq!(
        plan(&v2).await,
        seen(&[
            ("Agreed", "private", false),
            ("Final text", "workspace", true),
            ("First sketch", "private", false),
            ("plan", "workspace", true),
            ("Rough idea", "private", false),
            ("shared-name", "private", false),
            ("Text at release", "private", false),
            (
                "Verified on 2025-01-09, to be checked again every 30 days. Carried over from Zack v1.",
                "workspace",
                true
            ),
            ("working-name", "private", false),
        ])
    );
    let unlogged = "SELECT count(*) FROM page_versions WHERE markdown='Before' AND scope='private' AND NOT audience_verified";
    assert_eq!(count(&v2, unlogged).await, 1);
    let before = everything(&v2).await;
    let again = rest(false).await.unwrap();
    assert_eq!((again.changes(), again.applied), (0, true), "{again:?}");
    assert_eq!(everything(&v2).await, before);

    // The same workspace as the first released importer left it, and somebody has worked in it since.
    as_first_released(&v2).await;
    let (ada, bob) = (signed_in(&v2, "ada").await, signed_in(&v2, "bob").await);
    let read = json!({"ref":format!("page:{HANDBUCH}")});
    let page = call(&v2, ada, "page.get", read.clone()).await;
    let edit = json!({"id":HANDBUCH,"expected":page["rev"],"slug":"handbuch","title":"Handbuch","markdown":"Written in v2",
        "purpose":page["purpose"],"scope":"workspace"});
    call(&v2, ada, "page.save", edit).await;

    // Others keep what is public today: no old text, no other name, no fact.
    let epoch = "SELECT access_epoch FROM workspaces";
    let started = count(&v2, epoch).await;
    let held = "SELECT (SELECT count(*) FROM page_versions WHERE NOT audience_verified)*100
        +(SELECT count(*) FROM page_aliases WHERE NOT audience_verified)*10+(SELECT count(*) FROM memory_facts WHERE NOT audience_verified)";
    run(&v2, &format!("BEGIN;{REPAIR};COMMIT;")).await;
    // Of the page edited above that includes the text the import ended with.
    assert_eq!(count(&v2, held).await, 534);
    assert_eq!(count(&v2, epoch).await, started + 1);
    let repaired = everything(&v2).await;
    run(&v2, &format!("BEGIN;{REPAIR};COMMIT;")).await;
    assert_eq!(everything(&v2).await, repaired);
    let history = json!({"page":PLAN});
    let shown = call(&v2, bob, "page.history", history.clone()).await;
    assert!(!shown.to_string().contains("Text at release"));
    assert!(!shown.to_string().contains("First sketch"));

    // Looking changes nothing, and neither does a run that breaks near its end.
    let dry = rest(true).await.unwrap();
    assert!(dry.dry_run && !dry.applied && dry.changes() > 0);
    assert_eq!(everything(&v2).await, repaired);
    run(&v2, "CREATE FUNCTION stop() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RAISE EXCEPTION ''no''; END';
        CREATE TRIGGER stop BEFORE INSERT ON legacy_records FOR EACH ROW WHEN (NEW.source_table='client') EXECUTE FUNCTION stop()").await;
    let broken = rest(false).await.unwrap_err();
    assert!(broken.contains("archive"), "{broken}");
    assert_eq!(everything(&v2).await, repaired);
    run(&v2, "DROP FUNCTION stop CASCADE").await;

    let done = rest(false).await.unwrap();
    assert_eq!(done.blockers, Vec::<String>::new());
    assert!(done.applied);
    assert_eq!(json!(done.kinds), json!(dry.kinds));
    assert_eq!(json!(done.archive), json!(dry.archive));
    // The suggestion rests on a text that is gone, so what was written in v2 stands.
    let suggestions = kind(&done, "page suggestions");
    assert_eq!((suggestions.taken_over, suggestions.changed_in_v2), (1, 1));
    assert_eq!(
        call(&v2, ada, "page.get", read).await["markdown"],
        "Written in v2"
    );
    let report = json!(done).to_string();
    for text in [
        "Final text",
        "Which port",
        "Client\"",
        "zk_",
        "never-copied",
    ] {
        assert!(!report.contains(text), "{text}");
    }
    assert_eq!(
        plan(&v2).await,
        seen(&[
            ("Agreed", "private", false),
            ("Final text", "workspace", true),
            ("Final text", "workspace", true),
            ("First sketch", "private", false),
            ("plan", "workspace", true),
            ("Rough idea", "private", false),
            ("shared-name", "private", false),
            ("Text at release", "private", false),
            (
                "Verified on 2025-01-09, to be checked again every 30 days. Carried over from Zack v1.",
                "workspace",
                true
            ),
            ("working-name", "private", false),
        ])
    );
    assert_eq!(count(&v2, unlogged).await, 1);
    let shown = call(&v2, bob, "page.history", history).await.to_string();
    assert!(
        shown.contains("Final text")
            && !shown.contains("Text at release")
            && !shown.contains("First sketch")
    );
    for (sql, expected) in [
        (
            "SELECT count(*) FROM comments c JOIN actors a ON a.id=c.author_id WHERE a.handle='bob'
               AND c.body='Done on 2025-02-05. Carried over from Zack v1.' AND c.created_at='2025-02-05Z'",
            1,
        ),
        (
            "SELECT count(*) FROM comments WHERE body='Resolved on 2025-02-03: the comment by @bob from 2025-02-01. Carried over from Zack v1.'",
            1,
        ),
        (
            "SELECT count(*) FROM memory_edges e JOIN memory_entities c ON c.id=e.from_id JOIN memory_entities p ON p.id=e.to_id
             WHERE e.predicate='part of' AND e.scope='workspace' AND c.object_id='40000000-0000-4000-8000-000000000003'
               AND p.object_id='40000000-0000-4000-8000-000000000001'",
            1,
        ),
        (
            "SELECT count(*) FROM memory_edges e JOIN actors a ON a.id=e.owner_id WHERE e.predicate='part of' AND e.scope='private' AND a.handle='bob'",
            1,
        ),
        // A name from the draft leads nowhere for people who should not know it.
        (
            "SELECT count(*) FROM memory_edges e JOIN memory_entities p ON p.id=e.to_id WHERE e.predicate='wikilink'
               AND e.scope='workspace' AND p.object_id='40000000-0000-4000-8000-000000000003'",
            0,
        ),
        (
            "SELECT count(*) FROM requests WHERE state='pending' AND body::text LIKE '%Which port?%It is free%'",
            1,
        ),
        // Sessions, stored keys and the token in a note never get here.
        (
            "SELECT count(*) FROM legacy_records WHERE data::text ~ 'never-copied|zk_ABC' OR source_table IN ('session','key_version')",
            0,
        ),
        (
            "SELECT count(*) FROM legacy_records WHERE source_table='client' AND data->>'name'='Client' AND private_to IS NULL",
            1,
        ),
    ] {
        assert_eq!(count(&v2, sql).await, expected, "{sql}");
    }
    assert!(done.removed_secrets >= 1);

    // Owners read the archive, people what was theirs alone, agents nothing, and nobody writes.
    let mut runtime = v2.acquire().await.unwrap();
    let mut reads = async |who: &str, sql: &str| -> Result<i64, sqlx::Error> {
        let actor: Id = sqlx::query_scalar("SELECT id FROM actors WHERE handle=$1")
            .bind(who)
            .fetch_one(&v2)
            .await?;
        sqlx::query(
            "SELECT set_config('zack.workspace_id',$1,false),set_config('zack.actor_id',$2,false)",
        )
        .bind(ada.workspace.to_string())
        .bind(actor.to_string())
        .execute(&mut *runtime)
        .await?;
        sqlx::query("SET ROLE zack_runtime")
            .execute(&mut *runtime)
            .await?;
        let rows = sqlx::query_scalar(sql).fetch_one(&mut *runtime).await;
        sqlx::query("RESET ROLE").execute(&mut *runtime).await?;
        rows
    };
    let shared = "SELECT count(*) FROM legacy_records WHERE private_to IS NULL";
    let own = "SELECT count(*) FROM legacy_records WHERE private_to IS NOT NULL";
    assert!(reads("ada", shared).await.unwrap() > 0);
    assert!(reads("ada", own).await.unwrap() > 0);
    assert_eq!(reads("bob", shared).await.unwrap(), 0);
    let quiet = "SELECT count(*) FROM legacy_records WHERE subject='page:40000000-0000-4000-8000-000000000002'";
    assert!(reads("bob", quiet).await.unwrap() > 0);
    assert_eq!(reads("ada", quiet).await.unwrap(), 0);
    let all = "SELECT count(*) FROM legacy_records";
    assert_eq!(reads("ada-agent", all).await.unwrap(), 0);
    let write = "WITH d AS (DELETE FROM legacy_records RETURNING 1) SELECT count(*) FROM d";
    assert!(reads("ada", write).await.is_err());
    drop(runtime);

    // Twice in a row, the second run finds nothing left to do.
    let before = everything(&v2).await;
    let again = rest(false).await.unwrap();
    assert_eq!((again.changes(), again.applied), (0, true), "{again:?}");
    assert_eq!(everything(&v2).await, before);

    // What came over works like anything made in v2.
    let open = call(&v2, ada, "proposal.list", json!({})).await["items"].clone();
    let suggestion = open
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "suggestion")
        .unwrap()
        .clone();
    let approve = json!({"id":suggestion["id"],"expected":suggestion["rev"],"decision":"approve"});
    call(&v2, ada, "proposal.resolve", approve).await;
    let page = call(&v2, bob, "page.get", json!({"ref":format!("page:{PLAN}")})).await;
    assert_eq!(page["markdown"], "Better text");
    // And stays, whatever is run again.
    let last = rest(false).await.unwrap();
    assert_eq!(last.changes(), 0, "{last:?}");

    // Times of another copy of v1 say nothing about these rows.
    run(
        &v1,
        "UPDATE doc SET body_md='Changed in v1' WHERE slug='plan'",
    )
    .await;
    let before = everything(&v2).await;
    let other = rest(false).await.unwrap();
    assert!(!other.applied);
    assert!(
        other.blockers[0].contains("not the v1 copy that was imported"),
        "{:?}",
        other.blockers
    );
    assert_eq!(everything(&v2).await, before);
}
