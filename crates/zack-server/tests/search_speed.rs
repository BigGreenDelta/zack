//! How long the real `search` takes in a workspace with 5,000 issues and 1,000 long pages.
//! The goal is 50 ms on a quiet machine. A shared runner may be slower, so the test compares
//! with the search by words alone, measured in the same run.
mod search;
use search::{World, large, model, questions, reads, say};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use zack_memory::meaning::Model;

const ISSUES: usize = 5_000;
const PAGES: usize = 1_000;
const GOAL: Duration = Duration::from_millis(50);
/// So many times faster than by words alone. Measured in CI: 8 to 34 times, whatever machine it gets. If it looked at
/// everything it would be no faster at all.
const FASTER: u32 = 6;
/// What no machine may need, so that a slow search by words alone does not hide a slow one with
/// meaning. The slowest runner so far needed 69 ms with meaning and 1.8 s by words alone.
const MOST: Duration = Duration::from_millis(500);
const MOST_BY_WORDS: Duration = Duration::from_secs(5);

/// Times of all questions, shortest first.
async fn times(w: &World, asked: &[String]) -> Vec<Duration> {
    let mut times = vec![];
    for round in 0..3 {
        for question in asked {
            let start = Instant::now();
            let hits = w.ask(question).await;
            // The first round only fills the caches.
            if round > 0 {
                times.push(start.elapsed());
            }
            std::hint::black_box(hits);
        }
    }
    times.sort();
    times
}
fn p95(name: &str, times: &[Duration]) -> Duration {
    let at = |part: usize| times[times.len() * part / 100];
    say(format!(
        "{name}: median {:?}, p95 {:?}, slowest {:?}",
        at(50),
        at(95),
        times[times.len() - 1]
    ));
    at(95)
}

#[tokio::test(flavor = "multi_thread")]
async fn search_stays_fast_in_a_large_workspace() {
    let Some(model) = model() else { return };
    let w = World::new().await;
    let mut asked: Vec<String> = questions().long.into_iter().map(|l| l.q).collect();
    asked.extend(large(&w, &model, ISSUES, PAGES).await);
    for table in [
        "search_sources",
        "search_postings",
        "issues",
        "pages",
        "memory_entities",
        "search_documents",
        "search_passages",
    ] {
        sqlx::query(&format!("VACUUM ANALYZE {table}"))
            .execute(&w.admin)
            .await
            .unwrap();
    }
    let passages: i64 =
        sqlx::query_scalar("SELECT count(*) FROM search_passages WHERE workspace_id=$1")
            .bind(w.ada.workspace)
            .fetch_one(&w.admin)
            .await
            .unwrap();
    say(format!(
        "{ISSUES} issues, {PAGES} pages, {passages} passages"
    ));

    // Slow, so a few questions are enough.
    let some: Vec<String> = asked.iter().step_by(8).cloned().collect();
    let by_words = p95("by words", &times(&w, &some).await);
    let limit = (by_words / FASTER).min(MOST);
    let mut alone = vec![];
    for question in &asked {
        let start = Instant::now();
        std::hint::black_box(model.embed(question));
        alone.push(start.elapsed());
    }
    alone.sort();
    p95("the model alone", &alone);
    assert!(w.core.model.set(Arc::new(model)).is_ok());
    let mut both = p95("by words and meaning", &times(&w, &asked).await);
    // Other work on a shared runner slows one pass down. Search that is too slow fails all three.
    for _ in 0..2 {
        if both >= limit {
            both = p95("by words and meaning, again", &times(&w, &asked).await);
        }
    }
    // One word that no text has is looked up among all words of the workspace. Not in the limit.
    let misspelled = [
        "Rufbereitschfat",
        "Urlaubsantarg",
        "Eigenbleeg",
        "retentoin",
    ];
    let misspelled = p95(
        "misspelled words",
        &times(&w, &misspelled.map(String::from)).await,
    );
    // Which index was read most says where a slow search lost its time.
    if both >= limit || by_words >= MOST_BY_WORDS || misspelled >= MOST_BY_WORDS {
        say(format!("over its limit, read most: {:?}", reads(&w).await));
    }
    w.teardown().await;
    say(format!(
        "p95 {both:?}, limit in this run {limit:?}, goal {GOAL:?}"
    ));
    assert!(both < limit, "p95 {both:?}, limit {limit:?}");
    assert!(by_words < MOST_BY_WORDS, "by words {by_words:?}");
    assert!(misspelled < MOST_BY_WORDS, "misspelled {misspelled:?}");
}
