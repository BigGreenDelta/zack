//! Run on a disposable database with --ignored --nocapture. No production data is used.
mod common;

use sqlx::PgPool;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tracing::{Subscriber, span};
use zack_core::sync;
use zack_proto::{Id, Seq};

struct Queries(Arc<AtomicUsize>);
impl Subscriber for Queries {
    fn enabled(&self, m: &tracing::Metadata<'_>) -> bool {
        m.target() == "sqlx::query"
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        if event.metadata().target() == "sqlx::query" {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

fn memory() -> String {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .filter(|s| s.starts_with("VmRSS:") || s.starts_with("VmHWM:"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[tokio::test]
#[ignore = "loads 270,000 synthetic CRM rows into a disposable database"]
async fn cold_snapshot_omits_imported_activities() {
    let pool = PgPool::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    zack_core::run_migrations(&pool, &migrations).await.unwrap();
    let who = common::workspace(&pool).await;
    let pipeline = Id::new_v4();
    let stage = Id::new_v4();
    let stages = serde_json::json!([
        {"id":stage,"name":"Open","kind":"open","probability":40},
        {"id":Id::new_v4(),"name":"Won","kind":"won","probability":100},
        {"id":Id::new_v4(),"name":"Lost","kind":"lost","probability":0}
    ]);
    sqlx::query("INSERT INTO crm_pipelines(workspace_id,id,name,stages) VALUES ($1,$2,'Sales',$3)")
        .bind(who.workspace)
        .bind(pipeline)
        .bind(stages)
        .execute(&pool)
        .await
        .unwrap();
    for sql in [
        "INSERT INTO companies(workspace_id,creator_id,name)
            SELECT $1,$2,'Company '||n FROM generate_series(1,10000) n",
        "INSERT INTO contacts(workspace_id,creator_id,name,companies,email,phone)
            SELECT $1,$2,CASE WHEN n=1 THEN 'Nora Arden-Pierce' ELSE 'Person '||n END,ARRAY[id],
               CASE WHEN n=1 THEN 'nora.arden+sales@cedarworks.test' ELSE left(md5(n::text),8)||'@'||left(id::text,8)||'.test' END,
               CASE WHEN n=1 THEN '+493065478239' ELSE '+1'||lpad((abs(hashtext(n::text)::bigint))::text,10,'0') END
            FROM (SELECT id,row_number() OVER () n FROM companies CROSS JOIN generate_series(1,5) WHERE workspace_id=$1) people",
    ] {
        sqlx::query(sql).bind(who.workspace).bind(who.actor).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO deals(workspace_id,creator_id,name,companies,contacts,pipeline_id,stage_id,currency)
        SELECT $1,$2,'Deal '||name,companies,ARRAY[id],$3,$4,'EUR' FROM contacts WHERE workspace_id=$1 LIMIT 10000")
        .bind(who.workspace).bind(who.actor).bind(pipeline).bind(stage).execute(&pool).await.unwrap();
    // Build the synthetic customer documents in bulk, in the same form as index::refresh.
    let mut batch = pool.begin().await.unwrap();
    sqlx::query("CREATE TEMP TABLE customers ON COMMIT DROP AS
        SELECT 'contact' AS kind,id,name,rev,zack_customer_text(k) AS body FROM contacts k WHERE workspace_id=$1
        UNION ALL SELECT 'company',id,name,rev,zack_customer_text(k) FROM companies k WHERE workspace_id=$1
        UNION ALL SELECT 'deal',id,name,rev,zack_customer_text(k) FROM deals k WHERE workspace_id=$1")
        .bind(who.workspace).execute(&mut *batch).await.unwrap();
    sqlx::query(
        "INSERT INTO memory_entities(workspace_id,kind,object_id,display_name,canonical_ref)
        SELECT $1,kind,id,name,kind||':'||id FROM customers",
    )
    .bind(who.workspace)
    .execute(&mut *batch)
    .await
    .unwrap();
    sqlx::query("ANALYZE memory_entities")
        .execute(&mut *batch)
        .await
        .unwrap();
    // Give the foreign key and posting triggers statistics before the large insert.
    // Otherwise an empty test database can scan the whole table for each document.
    for limit in [500_i64, 70000] {
        sqlx::query(r"INSERT INTO search_documents(workspace_id,entity_id,source_rev,title,normalized_text,content_digest)
            SELECT $1,e.id,k.rev,k.name,lower(regexp_replace(normalize(k.body),'\s+',' ','g')),
                   sha256(convert_to(k.name,'UTF8')||decode('00','hex')||convert_to(k.body,'UTF8'))
            FROM customers k JOIN memory_entities e ON e.workspace_id=$1 AND e.kind=k.kind AND e.object_id=k.id
            WHERE NOT EXISTS (SELECT FROM search_documents d WHERE d.workspace_id=$1 AND d.entity_id=e.id)
            LIMIT $2")
            .bind(who.workspace).bind(limit).execute(&mut *batch).await.unwrap();
        sqlx::query("ANALYZE search_documents")
            .execute(&mut *batch)
            .await
            .unwrap();
    }
    batch.commit().await.unwrap();
    sqlx::query("ANALYZE").execute(&pool).await.unwrap();
    // Import into populated indexes. Without statistics an empty database can
    // retain a sequential scan inside the per-note trigger for the entire import.
    sqlx::query("INSERT INTO contact_notes(workspace_id,author_id,contact_id,contacts,at,kind,text,source)
            SELECT $1,$2,id,ARRAY[id],now(),'note','Imported '||n,'file' FROM contacts CROSS JOIN generate_series(1,4) n WHERE workspace_id=$1").bind(who.workspace).bind(who.actor).execute(&pool).await.unwrap();
    sqlx::query("VACUUM ANALYZE search_postings")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ANALYZE").execute(&pool).await.unwrap();
    let ready:i64 = sqlx::query_scalar("SELECT count(*) FROM search_sources WHERE workspace_id=$1 AND kind='contact_note' AND rev=document_rev")
        .bind(who.workspace).fetch_one(&pool).await.unwrap();
    assert_eq!(ready, 200000);
    let options: sqlx::postgres::PgConnectOptions =
        std::env::var("DATABASE_URL").unwrap().parse().unwrap();
    let pool = PgPool::connect_with(options.options([("role", "zack_runtime")]))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    zack_core::access::scope_tx(&mut tx, who.workspace, Some(who.actor))
        .await
        .unwrap();
    let mut slow = vec![];
    for query in [
        "Ada",
        "nora.arden+sales@cedarworks.test",
        "+493065478239",
        "cedarworks.test",
        "Arden-Pierce",
    ] {
        let mut times = vec![];
        for _ in 0..3 {
            let input = serde_json::from_value(serde_json::json!({"query":query})).unwrap();
            let start = Instant::now();
            let hits = zack_memory::search::search(&mut tx, who, input, None)
                .await
                .unwrap();
            times.push(start.elapsed());
            if query != "Ada" {
                assert_eq!(hits.items[0].title, "Nora Arden-Pierce");
            }
        }
        times.sort();
        eprintln!("{query} in {times:?}");
        if query != "Ada" && times[1] >= Duration::from_millis(300) {
            slow.push(query);
        }
    }
    tx.commit().await.unwrap();
    let statements = Arc::new(AtomicUsize::new(0));
    let _guard = tracing::subscriber::set_default(Queries(statements.clone()));
    let before = memory();
    let start = Instant::now();
    let mut cursor = None;
    let mut counts = std::collections::BTreeMap::new();
    let mut pages = 0;
    loop {
        let page = sync::sync_page(&pool, who, Seq::ZERO, None, Some(500), cursor.as_deref())
            .await
            .unwrap();
        pages += 1;
        if pages == 1 {
            let elapsed = start.elapsed();
            let sql = statements.load(Ordering::Relaxed);
            eprintln!(
                "Cold build {elapsed:?}, {sql} statements, before {before}, after {}",
                memory()
            );
            assert!(elapsed < Duration::from_secs(15));
            assert!((28..100).contains(&sql), "{sql} statements");
        }
        for row in page.objects.unwrap() {
            *counts.entry(row.kind).or_insert(0usize) += 1;
        }
        cursor = page.cursor;
        if cursor.is_none() {
            break;
        }
    }
    eprintln!(
        "{pages} pages, counts {counts:?}, {} statements, {}",
        statements.load(Ordering::Relaxed),
        memory()
    );
    assert_eq!(counts["contact"], 50000);
    assert_eq!(counts["company"], 10000);
    assert_eq!(counts["deal"], 10000);
    assert!(!counts.contains_key("contact_note"));
    assert!(slow.is_empty(), "Search took at least 300 ms for {slow:?}");
}
