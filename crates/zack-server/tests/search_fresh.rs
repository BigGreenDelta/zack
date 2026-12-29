//! Search right after an import, when the numbers of Postgres about the tables are still those
//! from before it. A query that relied on them took 19 s for a single question.
mod search;
use search::{World, large, model, say};
use std::time::{Duration, Instant};

/// Far from what it needs, about 0.2 s, and far from what it needed.
const LIMIT: Duration = Duration::from_secs(5);

/// The numbers know a small workspace. Then it grows, or a second one comes that they do not know.
async fn right_after_an_import(second: bool) {
    let Some(model) = model() else { return };
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let server = sqlx::PgPool::connect(&url).await.unwrap();
    let name = format!("zack_fresh_{}", zack_proto::Id::new_v4().simple());
    let run = async |sql: String| sqlx::raw_sql(&sql).execute(&server).await.unwrap();
    run(format!("CREATE DATABASE {name}")).await;
    let own: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
    let own = own.database(&name);
    let mut w = World::at(own.clone()).await;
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
        w = World::at(own).await;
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
    run(format!("DROP DATABASE {name} WITH (FORCE)")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn search_is_fast_right_after_a_workspace_grew() {
    right_after_an_import(false).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn search_is_fast_right_after_a_second_workspace_came() {
    right_after_an_import(true).await;
}
