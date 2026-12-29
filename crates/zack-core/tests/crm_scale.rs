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
        "INSERT INTO contacts(workspace_id,creator_id,name,companies)
            SELECT $1,$2,'Person '||n||'-'||id,ARRAY[id] FROM companies CROSS JOIN generate_series(1,5) n WHERE workspace_id=$1",
        "INSERT INTO contact_notes(workspace_id,author_id,contact_id,contacts,at,kind,text,source)
            SELECT $1,$2,id,ARRAY[id],now(),'note','Imported '||n,'file' FROM contacts CROSS JOIN generate_series(1,4) n WHERE workspace_id=$1"
    ]{
        sqlx::query(sql).bind(who.workspace).bind(who.actor).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO deals(workspace_id,creator_id,name,companies,contacts,pipeline_id,stage_id,currency)
        SELECT $1,$2,'Deal '||name,companies,ARRAY[id],$3,$4,'EUR' FROM contacts WHERE workspace_id=$1 LIMIT 10000")
        .bind(who.workspace).bind(who.actor).bind(pipeline).bind(stage).execute(&pool).await.unwrap();
    let ready:i64 = sqlx::query_scalar("SELECT count(*) FROM search_sources WHERE workspace_id=$1 AND kind='contact_note' AND rev=document_rev")
        .bind(who.workspace).fetch_one(&pool).await.unwrap();
    assert_eq!(ready, 200000);
    let options: sqlx::postgres::PgConnectOptions =
        std::env::var("DATABASE_URL").unwrap().parse().unwrap();
    let pool = PgPool::connect_with(options.options([("role", "zack_runtime")]))
        .await
        .unwrap();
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
}
