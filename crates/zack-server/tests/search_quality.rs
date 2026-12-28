//! What people find: questions in German and English through the real `search`
//! operation, with the real model, real access checks and private pages in the way.
//! Needs `DATABASE_URL`, and `ZACK_SEARCH_MODEL_DIR` with the pinned files, as in CI.
#![cfg(feature = "search-model")]
mod search;
use search::{CITIES, Long, OFFICE, World, long_pages, model, questions, say};
use serde_json::Value;
use std::sync::Arc;
use zack_core::meaning::fill;
use zack_memory::meaning::Model;

/// How often the right page was first and among the first five, and how often its excerpt
/// showed the answer.
#[derive(Default, Debug)]
struct Score {
    first: usize,
    five: usize,
    shown: usize,
    of: usize,
}
impl Score {
    fn add(&mut self, query: &str, page: &str, answer: &str, hits: &[Value]) {
        let place = hits.iter().position(|h| h["source"]["ref"] == page);
        let excerpt = place.map(|n| hits[n]["excerpt"].as_str().unwrap().replace("**", ""));
        let shown = excerpt.as_deref().is_some_and(|e| e.contains(answer));
        self.of += 1;
        self.first += usize::from(place == Some(0));
        self.five += usize::from(place.is_some_and(|n| n < 5));
        self.shown += usize::from(shown);
        if place != Some(0) || !shown {
            let above: Vec<_> = hits.iter().take(3).map(|h| &h["title"]).collect();
            println!("  {place:?} shown {shown} | {query} | {above:?} | {excerpt:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn people_find_the_right_page() {
    let Some(model) = model() else { return };
    let w = World::new().await;
    let questions = questions();

    // Three hundred short pages, each with the same text as a fact, as in the audit.
    let mut office = vec![];
    for (i, line) in OFFICE.lines().enumerate() {
        let [title, text, question] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("{line}")
        };
        for (j, city) in CITIES.iter().enumerate() {
            let number = (8 + (3 * i + 7 * j) % 15).to_string();
            let text = format!("{city} — {}", text.replace("{x}", &number));
            let title = format!("{city} {title}");
            let page = w.page("workspace", &title, &text).await;
            w.fact(&page, &text).await;
            if j == i % 10 {
                // Ada's private page is the better answer. Bob must never notice it.
                let private = format!("{question} {text}");
                w.page("private", question, &private).await;
                office.push((question.to_owned(), title, page, number));
            }
        }
    }
    let mut pages = std::collections::HashMap::new();
    for (name, title, text) in long_pages() {
        pages.insert(name, w.page("workspace", &title, &text).await);
    }

    let by_words = w.ask(&office[0].0).await;
    let background: Arc<dyn Model> = Arc::new(model.beside(2));
    while fill(&w.core, w.ada.workspace, &background, 64)
        .await
        .unwrap()
        > 0
    {}
    // Filling alone changes nothing before the model is there to read the question.
    assert_eq!(w.ask(&office[0].0).await, by_words);
    assert!(w.core.model.set(Arc::new(model)).is_ok());

    let names = ["same words", "other words", "other language"];
    let mut audit = Score::default();
    for (group, name) in office.chunks(10).zip(names) {
        println!("{name}");
        let mut score = Score::default();
        for (question, _, page, number) in group {
            let hits = w.ask(question).await;
            score.add(question, page, number, &hits);
            audit.add(question, page, number, &hits);
        }
        say(format!("{name}: {score:?}"));
    }
    say(format!("the 30 questions of the audit: {audit:?}"));
    let mut titles = Score::default();
    for (_, title, page, number) in &office {
        titles.add(title, page, number, &w.ask(title).await);
    }
    say(format!("exact titles: {titles:?}"));
    let mut long = Score::default();
    for Long { q, page, answer } in &questions.long {
        long.add(q, &pages[page], answer, &w.ask(q).await);
    }
    say(format!("20 new questions about long pages: {long:?}"));
    let mut silent = [0, 0];
    for (n, set) in [&questions.nothing, &questions.missing]
        .into_iter()
        .enumerate()
    {
        for question in set {
            let hits = w.ask(question).await;
            silent[n] += usize::from(hits.is_empty());
            if let Some(hit) = hits.first() {
                println!("  {} hits | {question} | {}", hits.len(), hit["title"]);
            }
        }
    }
    say(format!(
        "found nothing: foreign topics {}/10, right city but no page {}/10",
        silent[0], silent[1]
    ));
    w.teardown().await;

    assert!(audit.first >= 24 && audit.five >= 29, "{audit:?}");
    assert_eq!(titles.first, 30, "{titles:?}");
    // Written before any tuning. Measured 16 and 20, and 9 foreign topics without a hit.
    assert!(long.first >= 15 && long.five >= 19, "{long:?}");
    assert!(silent[0] >= 8, "{silent:?}");
}
