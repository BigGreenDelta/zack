//! Search while Postgres expects something else than what is there: right after an import, and beside
//! many small workspaces. A query that relied on it took 19 s for a single question.
mod search;
use search::{World, large, model, reads, say};
use sqlx::{PgPool, postgres::PgConnectOptions};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Far from what it needs, about 0.2 s, and far from what it needed.
const LIMIT: Duration = Duration::from_secs(5);

/// A database of its own, because these tests change what Postgres knows about the tables.
struct Own {
    server: PgPool,
    name: String,
    options: PgConnectOptions,
}
impl Own {
    async fn new() -> Self {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        let server = PgPool::connect(&url).await.unwrap();
        let name = format!("zack_fresh_{}", zack_proto::Id::new_v4().simple());
        let create = format!("CREATE DATABASE {name}");
        sqlx::raw_sql(&create).execute(&server).await.unwrap();
        let options: PgConnectOptions = url.parse().unwrap();
        Self {
            server,
            options: options.database(&name),
            name,
        }
    }
    async fn drop(self) {
        let drop = format!("DROP DATABASE {} WITH (FORCE)", self.name);
        sqlx::raw_sql(&drop).execute(&self.server).await.unwrap();
    }
}

/// The numbers know a small workspace. Then it grows, or a second one comes that they do not know.
async fn right_after_an_import(second: bool) {
    let Some(model) = model() else { return };
    let own = Own::new().await;
    let mut w = World::at(own.options.clone()).await;
    large(&w, &model, 40, 10).await;
    for table in [
        "search_sources",
        "search_postings",
        "issues",
        "pages",
        "memory_entities",
        "search_documents",
        "search_passages",
    ] {
        // Or Postgres collects them anew in the middle of the test.
        let off = format!("ALTER TABLE {table} SET (autovacuum_enabled=false)");
        sqlx::raw_sql(&off).execute(&w.admin).await.unwrap();
    }
    sqlx::raw_sql("ANALYZE").execute(&w.admin).await.unwrap();
    if second {
        w = World::at(own.options.clone()).await;
    }
    let asked = large(&w, &model, 500, 100).await;
    let plain = asked
        .iter()
        .map(String::as_str)
        .filter(|q| !q.contains('?'));
    let mut slowest = Duration::ZERO;
    for question in ["Rufbereitschfat", "Urlaubsantarg"]
        .into_iter()
        .chain(plain.take(4))
    {
        let start = Instant::now();
        let answer = tokio::time::timeout(LIMIT, w.ask(question)).await;
        assert!(answer.is_ok(), "{question}: more than {LIMIT:?}");
        slowest = slowest.max(start.elapsed());
    }
    say(format!(
        "after an import, second workspace {second}: slowest {slowest:?}"
    ));
    w.admin.close().await;
    w.core.pool.close().await;
    own.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn search_is_fast_right_after_a_workspace_grew() {
    right_after_an_import(false).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn search_is_fast_right_after_a_second_workspace_came() {
    right_after_an_import(true).await;
}

/// Counted, not timed, so a busy machine changes nothing. Walking all 600 documents again for each hit
/// reads 360,000 entries for one question.
async fn reads_little(meaning: bool, unknown: bool) {
    let Some(model) = model() else { return };
    const ROUNDS: usize = 40;
    const MOST: i64 = 30_000;
    let own = Own::new().await;
    let w = World::at(own.options.clone()).await;
    let asked = large(&w, &model, 500, 100).await;
    let mut sql = String::new();
    for table in [
        "search_sources",
        "search_postings",
        "issues",
        "pages",
        "memory_entities",
        "search_documents",
        "search_passages",
    ] {
        // As if this were one of 5,000 workspaces, the others small.
        sql += &format!(
            "ALTER TABLE {table} SET (autovacuum_enabled=false);
             ALTER TABLE {table} ALTER COLUMN workspace_id SET (n_distinct=5000);"
        );
    }
    sql += "ANALYZE;";
    if unknown {
        sql += "DELETE FROM pg_statistic WHERE starelid IN ('memory_entities'::regclass,'search_documents'::regclass);";
    }
    sqlx::raw_sql(&sql).execute(&w.admin).await.unwrap();
    if meaning {
        assert!(w.core.model.set(Arc::new(model)).is_ok());
    }
    // Each connection asks more than the five times after which Postgres may keep a plan.
    let question = asked.iter().find(|q| q.contains('?')).unwrap();
    for n in 0..ROUNDS {
        match n % 2 {
            0 => w.ask(question).await,
            _ => w.ask("Rufbereitschfat").await,
        };
    }
    let read = reads(&w).await;
    say(format!(
        "{ROUNDS} questions, meaning {meaning}, unknown {unknown}: read {read:?}"
    ));
    w.admin.close().await;
    own.drop().await;
    assert!(read[0].1 / (ROUNDS as i64) < MOST, "{read:?}");
}
#[tokio::test(flavor = "multi_thread")]
async fn a_large_workspace_among_small_ones_is_searched_by_words_with_few_reads() {
    reads_little(false, false).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn a_large_workspace_among_small_ones_is_searched_by_meaning_with_few_reads() {
    reads_little(true, false).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn a_search_without_statistics_reads_little() {
    reads_little(false, true).await;
}
