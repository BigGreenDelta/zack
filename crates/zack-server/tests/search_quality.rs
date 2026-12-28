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
use zack_proto::Id;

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

async fn read_all(w: &World, model: &Arc<dyn Model>) {
    let workspace = w.ada.workspace;
    while fill(&w.core, workspace, model, 64).await.unwrap() > 0 {}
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
    read_all(&w, &background).await;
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
    let (mut silent, mut unmarked) = ([0, 0], vec![]);
    for (n, set) in [&questions.nothing, &questions.missing]
        .into_iter()
        .enumerate()
    {
        for question in set {
            let answer = w.answer(question).await;
            let hits = answer["items"].as_array().unwrap();
            silent[n] += usize::from(hits.is_empty());
            if !marked(&answer) {
                unmarked.push((question, answer.clone()));
            }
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
    // Written before any tuning.
    assert!(long.first >= 12 && long.five >= 15, "{long:?}");
    assert!(silent[0] >= 8, "{silent:?}");
    assert!(unmarked.is_empty(), "{unmarked:?}");
}

/// Nothing in an answer passes for more than it is: every hit is called related, and the answer
/// says so at the top.
fn marked(answer: &Value) -> bool {
    let hits = answer["items"].as_array().unwrap();
    hits.iter().all(|h| h["found_by"] == "similarity")
        && hits.is_empty() == answer.get("hint").is_none()
}

/// Asks for something by its title, name, number, a quoted phrase or with a typo. It has to be
/// first and must not be called merely related.
async fn exact(w: &World, when: &str, asked: &[(String, String)]) {
    for (query, target) in asked {
        let answer = w.answer(query).await;
        let first = &answer["items"][0];
        assert_eq!(first["source"]["ref"], *target, "{when}: {query}: {answer}");
        assert_eq!(first["found_by"], "words", "{when}: {query}");
        assert!(answer.get("hint").is_none(), "{when}: {query}");
    }
}

/// The thirty records of the reviewer, their questions, and everything the word search alone
/// finds first. The model may add to that and take nothing away.
#[tokio::test(flavor = "multi_thread")]
async fn meaning_only_adds() {
    let Some(model) = model() else { return };
    let w = World::new().await;
    let questions = questions();
    let project = Id::new_v4();
    w.save("project", project, project, "Tulip", "").await;

    let ids: Vec<Id> = questions.records.iter().map(|_| Id::new_v4()).collect();
    let mut asked = vec![];
    for (record, id) in questions.records.iter().zip(&ids) {
        if record.q == "Z-42" {
            w.sql("UPDATE workspaces SET next_issue_number=42 WHERE id=$1")
                .await;
        }
        let title = record.on.map(|n| ids[n].to_string());
        let title = title.as_ref().unwrap_or(&record.title);
        let target = w
            .save(&record.kind, *id, project, title, &record.text)
            .await;
        asked.push((record.q.clone(), target));
    }
    // All of them share words with the record they ask for, or its number.
    let question = |q: &str| q.ends_with('?');
    let mut known: Vec<_> = asked.iter().filter(|a| !question(&a.0)).cloned().collect();
    assert_eq!(known.len(), 15);
    for (record, (_, target)) in questions.records.iter().zip(&asked) {
        if record.on.is_none() {
            known.push((record.title.clone(), target.clone()));
        }
        if record.q == "Z-42" {
            known.extend(["z-42", "z42", "Z 42"].map(|q| (q.into(), target.clone())));
        }
    }

    let background: Arc<dyn Model> = Arc::new(model.beside(2));
    exact(&w, "by words", &known).await;
    assert!(w.core.model.set(Arc::new(model)).is_ok());
    exact(&w, "before the model has read them", &known).await;
    read_all(&w, &background).await;
    exact(&w, "with the model", &known).await;

    let mut score = Score::default();
    for ((query, target), record) in asked.iter().zip(&questions.records) {
        score.add(query, target, &record.text, &w.ask(query).await);
    }
    say(format!("30 questions of the reviewer: {score:?}"));
    let (mut shown, mut unmarked) = (0, vec![]);
    for query in &questions.unanswered {
        let answer = w.answer(query).await;
        let hits = answer["items"].as_array().unwrap();
        if let Some(hit) = hits.first() {
            shown += 1;
            println!("  {} hits | {query} | {}", hits.len(), hit["title"]);
        }
        if !marked(&answer) {
            unmarked.push((query, answer));
        }
    }
    say(format!(
        "20 questions without an answer: {shown} show something, {} of them unmarked",
        unmarked.len()
    ));

    // Titles that contain each other. The order of the ids must not decide.
    let mut known = vec![];
    for (n, kind) in ["page", "issue", "project", "contact", "actor"]
        .into_iter()
        .enumerate()
    {
        for turned in [false, true] {
            let name = format!("Harbour {kind} {}", if turned { "north" } else { "south" });
            let longer = format!("{name} rules");
            let mut ids = [Id::new_v4(), Id::new_v4()];
            ids.sort();
            if turned {
                ids.reverse();
            }
            for (id, title) in ids.into_iter().zip([&name, &longer]) {
                let text = format!("{longer}. {longer} apply. Read {longer} first.");
                let target = if kind == "actor" {
                    let handle = format!("a{n}{}", id.simple());
                    w.sql(&format!(
                        "INSERT INTO actors(workspace_id,id,name,handle,kind) VALUES($1,'{id}','{title}','{handle}','human')"
                    ))
                    .await;
                    format!("actor:{id}")
                } else {
                    let own = if kind == "project" { id } else { project };
                    // The longer one repeats the words, so by them alone it would win.
                    let text = if *title == longer {
                        text.as_str()
                    } else {
                        "Empty."
                    };
                    w.save(kind, id, own, title, text).await
                };
                known.push((title.clone(), target.clone()));
                known.push((title.to_uppercase(), target.clone()));
                known.push((format!("\"{title}\""), target));
            }
        }
    }
    // Long names and pasted lines with a typo.
    let actor = Id::new_v4();
    w.sql(&format!(
        "INSERT INTO actors(workspace_id,id,name,handle,kind) VALUES($1,'{actor}','Mara Lou van Bergen','mara-bergen','human')"
    ))
    .await;
    for query in [
        "Mara Lou van Bergen",
        "Mara Lou van Bergne",
        "Mara Lou van Berg",
        "Bergne",
    ] {
        known.push((query.into(), format!("actor:{actor}")));
    }
    for n in 3197..3202 {
        let text = format!("Inspect line {n} and count remaining crates before closing.");
        let title = format!("Packaging run {n}");
        let run = w.save("issue", Id::new_v4(), project, &title, &text).await;
        if n == 3199 {
            let typo = text.replace("crates", "cratse");
            known.extend([text, typo, title].map(|q| (q, run.clone())));
        }
    }
    exact(&w, "newly written", &known).await;
    read_all(&w, &background).await;
    exact(&w, "newly read", &known).await;
    w.teardown().await;

    assert!(score.first >= 24 && score.five >= 24, "{score:?}");
    assert!(unmarked.is_empty(), "{unmarked:?}");
}
