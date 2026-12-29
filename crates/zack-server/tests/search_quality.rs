//! What people find: questions in German and English through the real `search`
//! operation, with the real model, real access checks and private pages in the way.
//! Needs `DATABASE_URL`, and `ZACK_SEARCH_MODEL_DIR` with the pinned files, as in CI.
mod search;
use search::{CITIES, Long, OFFICE, World, long_pages, model, questions, say};
use serde_json::Value;
use std::sync::Arc;
use zack_core::meaning::fill;
use zack_embed::Embedder;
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
        let place = hits.iter().position(|h| {
            h["source"]["ref"] == page || page.starts_with("contact:") && h["source_ref"] == page
        });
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

/// No text has these words, only almost.
const SLIPS: [&str; 6] = [
    "Reisekostenabrechung",
    "freezer thermosat",
    "Mara Lou van Bergne",
    "Mara Lou van Berg",
    "Bergne",
    "Inspect line 3199 and count remaining cratse before closing.",
];

/// Asks for something by its title, name, number, a quoted phrase or with a slip. It has to be
/// first, and only a slip may be called related.
async fn exact(w: &World, when: &str, asked: &[(String, String)]) {
    for (query, target) in asked {
        let answer = w.answer(query).await;
        let first = &answer["items"][0];
        assert_eq!(first["source"]["ref"], *target, "{when}: {query}: {answer}");
        let slip = SLIPS.contains(&query.as_str());
        let by = if slip { "similarity" } else { "words" };
        assert_eq!(first["found_by"], by, "{when}: {query}");
        assert_eq!(marked(&answer), slip, "{when}: {query}");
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
    // Agreed: related records may show, marked, for up to half of what nothing answers.
    assert!(shown <= 10, "{shown}");
    assert!(unmarked.is_empty(), "{unmarked:?}");
}

/// The records of the reviewer, asked by words, with the model before it has read them, and after.
struct Stages {
    w: World,
    project: Id,
    model: Option<Embedder>,
    background: Arc<dyn Model>,
}
const STAGES: [&str; 3] = [
    "by words",
    "before the model has read them",
    "with the model",
];
impl Stages {
    async fn new(model: Embedder) -> Self {
        let (w, project) = (World::new().await, Id::new_v4());
        w.save("project", project, project, "Tulip", "").await;
        for r in questions().records.iter().filter(|r| r.on.is_none()) {
            w.save(&r.kind, Id::new_v4(), project, &r.title, &r.text)
                .await;
        }
        Self {
            w,
            project,
            background: Arc::new(model.beside(2)),
            model: Some(model),
        }
    }
    async fn enter(&mut self, when: &str) {
        if when == STAGES[1] {
            let model = self.model.take().unwrap();
            assert!(self.w.core.model.set(Arc::new(model)).is_ok());
        } else if when == STAGES[2] {
            read_all(&self.w, &self.background).await;
        }
    }
}

/// A number means the issue, whatever else has that name.
#[tokio::test(flavor = "multi_thread")]
async fn a_number_is_the_issue_before_anything_with_that_name() {
    let Some(model) = model() else { return };
    let mut s = Stages::new(model).await;
    s.w.sql("UPDATE workspaces SET next_issue_number=42 WHERE id=$1")
        .await;
    let text = "Two screws.";
    let issue =
        s.w.save("issue", Id::new_v4(), s.project, "Shelf", text)
            .await;
    let page = s.w.page("workspace", "Z-42", "Z-42 z42 Z 42").await;
    s.w.save("contact", Id::new_v4(), s.project, "Z-42", "Z-42")
        .await;
    s.w.page("workspace", "ZCK-42", "ZCK-42").await;
    let known = ["Z-42", "z-42", "z42", "Z 42", "ZCK-42"].map(|q| (q.into(), issue.clone()));
    for when in STAGES {
        s.enter(when).await;
        exact(&s.w, when, &known).await;
        // The page with that name is still there.
        let hits = s.w.ask("Z-42").await;
        assert!(hits.iter().any(|h| h["source"]["ref"] == page), "{hits:?}");
    }
    s.w.teardown().await;
}

/// Whatever lacks a word is called related, with or without the model.
#[tokio::test(flavor = "multi_thread")]
async fn what_lacks_a_word_is_called_related() {
    let Some(model) = model() else { return };
    let mut s = Stages::new(model).await;
    let mut wrong = vec![];
    for when in STAGES {
        s.enter(when).await;
        for query in [
            "Sick leave unpaid",
            "Sick leave is not paid",
            "paid time off for cats",
            "Klara Weiß salary",
            "Klara Weiss Gehalt",
            "certificate after day four",
        ] {
            let answer = s.w.answer(query).await;
            if !marked(&answer) {
                wrong.push(format!("{when}: {query}: {}", answer["items"][0]["title"]));
            }
        }
    }
    s.w.teardown().await;
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// One small word turns a sentence around. The opposite is never called found.
#[tokio::test(flavor = "multi_thread")]
async fn an_opposite_is_called_related() {
    let Some(model) = model() else { return };
    let mut s = Stages::new(model).await;
    let pairs = [
        (
            "Turn on notifications to receive updates.",
            "Turn on notifications",
            "Turn off notifications",
        ),
        (
            "How to sign in to the dashboard.",
            "How to sign in",
            "How to sign out",
        ),
        (
            "Candidates under 18 need written permission.",
            "Candidates under 18",
            "Candidates over 18",
        ),
        (
            "Übernachtungskosten unter 100 Euro werden erstattet.",
            "Übernachtungskosten unter 100 Euro",
            "Übernachtungskosten über 100 Euro",
        ),
        (
            "Schalte abends das Licht im Flur an.",
            "Licht im Flur an",
            "Licht im Flur aus",
        ),
        (
            "Fahrten mit Helm sind versichert.",
            "Fahrten mit Helm",
            "Fahrten ohne Helm",
        ),
        ("Contact IT support by phone.", "IT support", "IT policy"),
    ];
    let support = "Support agents answer email. Contact our support team on weekdays.";
    s.w.page("workspace", "Customer support", support).await;
    let mut pages = vec![];
    for (n, (text, ..)) in pairs.iter().enumerate() {
        pages.push(s.w.page("workspace", &format!("Note {n}"), text).await);
    }
    let mut wrong = vec![];
    for when in STAGES {
        s.enter(when).await;
        for ((_, same, opposite), page) in pairs.iter().zip(&pages) {
            exact(&s.w, when, &[(same.to_string(), page.clone())]).await;
            let quoted = opposite.rsplit_once(' ').unwrap();
            let quoted = format!("\"{}\" {}", quoted.0, quoted.1);
            for query in [*opposite, &quoted] {
                let answer = s.w.answer(query).await;
                if !marked(&answer) {
                    wrong.push(format!("{when}: {query}: {}", answer["items"][0]));
                }
            }
        }
    }
    s.w.teardown().await;
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What the words alone put first stays there and shows them, once the model is on and once it
/// has read everything: with a typo, in a heading, and where the model does not read.
#[tokio::test(flavor = "multi_thread")]
async fn the_model_takes_no_first_place_from_the_words() {
    let Some(model) = model() else { return };
    let mut s = Stages::new(model).await;
    let line = |n: &str| format!("Inspect line {n} and count remaining crates before closing");
    let head = |n: &str, text: &str| format!("## {}.\n\n{text}", line(n));
    let shipping =
        "Wrap every parcel twice. Print the label and hand it to the driver before noon.";
    let safety = "Wear gloves and goggles. Keep the emergency exit clear at all times.";
    let note = format!("---\nnote: {}.\n---\n\nWater the plants.", line("4199"));
    let mut lines = vec![];
    for (n, title, text) in [
        ("5199", "Workshop instructions", head("5199", safety)),
        ("3199", "Studio handbook", head("3199", shipping)),
        ("4199", "Garden rules", note),
    ] {
        lines.push((n, s.w.page("workspace", title, &text).await));
    }
    let questions = questions();
    let records = questions.records.iter().map(|r| &r.q);
    let mut first = std::collections::HashMap::new();
    let mut wrong = vec![];
    for when in STAGES {
        s.enter(when).await;
        for (n, page) in &lines {
            // No text has "cratse" or "midnight". The one with all the other words is the closest.
            for (query, related) in [
                (line(n), false),
                (line(n).replace("crates", "cratse"), true),
                (line(n).replace("closing", "midnight"), true),
            ] {
                let answer = s.w.answer(&query).await;
                let hit = &answer["items"][0];
                let excerpt = hit["excerpt"].as_str().unwrap_or("").replace("**", "");
                if hit["source"]["ref"] != **page
                    || !excerpt.contains(&line(n))
                    || marked(&answer) != related
                {
                    wrong.push(format!("{when}: {query}: {hit}"));
                }
            }
        }
        for query in records.clone().chain(&questions.unanswered) {
            let answer = s.w.answer(query).await;
            let hit = &answer["items"][0];
            let now = hit["source"]["ref"].clone();
            if when == STAGES[0] {
                if hit["found_by"] == "words" {
                    first.insert(query, now);
                }
            } else if first.get(query).is_some_and(|before| *before != now) {
                wrong.push(format!("{when}: {query}: {hit}"));
            }
        }
    }
    s.w.teardown().await;
    assert!(first.len() >= 9, "{first:?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}
