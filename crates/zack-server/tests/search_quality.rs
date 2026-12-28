//! What people find: questions in German and English through the real `search`
//! operation, with the real model, real access checks and private pages in the way.
//! Needs `DATABASE_URL`, and `ZACK_SEARCH_MODEL_DIR` with the pinned files, as in CI.
#![cfg(feature = "search-model")]
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{path::Path, str::FromStr, sync::Arc, time::Duration};
use tokio::time::Instant;
use zack_core::{Core, Envelope, Output, Principal, auth, meaning::fill};
use zack_embed::Embedder;
use zack_memory::meaning::Model;
use zack_proto::{Id, Kind, operation};

const CITIES: [&str; 10] = [
    "Bremen", "Bristol", "Leipzig", "Glasgow", "Mainz", "Sydney", "Potsdam", "Denver", "Kiel",
    "Leeds",
];
/// Title, text, and the question for one of the ten cities. The first ten use the words
/// of the page, the next ten other words, the last ten the other language.
const OFFICE: &str = include_str!("search/office.txt");

#[derive(Deserialize)]
struct Questions {
    long: Vec<Long>,
    nothing: Vec<String>,
    missing: Vec<String>,
}
#[derive(Deserialize)]
struct Long {
    q: String,
    page: String,
    answer: String,
}

struct World {
    admin: PgPool,
    core: Arc<Core>,
    /// Owns every page.
    ada: Principal,
    /// Asks. Sees what is shared and nothing else.
    bob: Principal,
}
impl World {
    async fn new() -> Self {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        let admin = PgPool::connect(&url).await.expect("local Postgres");
        let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        zack_core::run_migrations(&admin, &migrations)
            .await
            .unwrap();
        let slug = format!("search-{}", Id::new_v4());
        let ada = auth::bootstrap_workspace(&admin, &slug, "Ada", "ada@example.test")
            .await
            .unwrap();
        let (actor, connection): (Id, Id) = sqlx::query_as(
            "WITH a AS (INSERT INTO actors(workspace_id,name,handle,kind) VALUES($1,'Bob','bob','human') RETURNING id)
             INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key)
             SELECT $1,a.id,'test','test','' FROM a RETURNING actor_id,id",
        )
        .bind(ada.workspace)
        .fetch_one(&admin)
        .await
        .unwrap();
        let bob = Principal {
            actor,
            connection,
            ..ada
        };
        let options = PgConnectOptions::from_str(&url)
            .unwrap()
            .options([("role", "zack_runtime")]);
        let pool = PgPoolOptions::new()
            .max_connections(6)
            .connect_with(options)
            .await
            .unwrap();
        let mut core = Core::new(pool, None);
        core.pgvector_enabled = true;
        Self {
            admin,
            core: Arc::new(core),
            ada,
            bob,
        }
    }
    async fn call(&self, who: Principal, op: &str, input: Value) -> Value {
        let operation = operation(op).unwrap();
        let input = operation
            .parse(input.to_string().as_bytes(), who.private)
            .unwrap();
        let envelope = Envelope {
            input,
            idempotency_key: (operation.kind != Kind::Read).then(|| Id::new_v4().to_string()),
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        match self.core.dispatch(who, envelope, deadline).await {
            Ok(Output::Public(value)) => value,
            Ok(_) => panic!("{op} answered with a secret"),
            Err(error) => panic!("{op}: {error:?}"),
        }
    }
    async fn page(&self, scope: &str, title: &str, text: &str) -> String {
        let id = Id::new_v4();
        let slug = format!("p-{id}");
        self.call(
            self.ada,
            "page.save",
            json!({"id":id,"expected":"0","slug":slug,"title":title,"markdown":text,
                   "purpose":"knowledge","scope":scope}),
        )
        .await;
        format!("page:{id}")
    }
    async fn fact(&self, page: &str, text: &str) {
        self.call(
            self.ada,
            "fact.record",
            json!({"id":Id::new_v4(),"page":page.trim_start_matches("page:"),"kind":"fact","text":text,
                   "source_ref":page,"valid_from":"2026-01-01T00:00:00Z"}),
        )
        .await;
    }
    async fn ask(&self, query: &str) -> Vec<Value> {
        let found = self
            .call(self.bob, "search", json!({"query":query,"limit":10}))
            .await;
        found["items"].as_array().unwrap().clone()
    }
    async fn teardown(self) {
        let sql = "SELECT table_name::text FROM information_schema.columns c JOIN information_schema.tables t
             USING (table_schema,table_name) WHERE table_schema='public' AND column_name='workspace_id' AND table_type='BASE TABLE'";
        let tables: Vec<String> = sqlx::query_scalar(sql)
            .fetch_all(&self.admin)
            .await
            .unwrap();
        let mut tx = self.admin.begin().await.unwrap();
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await
            .unwrap();
        for table in tables {
            sqlx::query(&format!("DELETE FROM {table} WHERE workspace_id=$1"))
                .bind(self.ada.workspace)
                .execute(&mut *tx)
                .await
                .unwrap();
        }
        sqlx::query("DELETE FROM workspaces WHERE id=$1")
            .bind(self.ada.workspace)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
}

fn model() -> Option<Embedder> {
    let Some(dir) = std::env::var_os("ZACK_SEARCH_MODEL_DIR") else {
        assert!(
            std::env::var_os("ZACK_SEARCH_MODEL_REQUIRED").is_none(),
            "the model files are missing"
        );
        eprintln!("skipped, ZACK_SEARCH_MODEL_DIR is not set");
        return None;
    };
    Some(Embedder::load(Path::new(&dir), 2).unwrap_or_else(|e| panic!("{e}")))
}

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
    let questions: Questions = serde_json::from_str(include_str!("search/questions.json")).unwrap();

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
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/search/pages");
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let title = text.lines().next().unwrap().trim_start_matches("# ");
        let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
        pages.insert(name, w.page("workspace", title, &text).await);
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
        println!("{name}: {score:?}");
    }
    println!("the 30 questions of the audit: {audit:?}");
    let mut titles = Score::default();
    for (_, title, page, number) in &office {
        titles.add(title, page, number, &w.ask(title).await);
    }
    println!("exact titles: {titles:?}");
    let mut long = Score::default();
    for Long { q, page, answer } in &questions.long {
        long.add(q, &pages[page], answer, &w.ask(q).await);
    }
    println!("20 new questions about long pages: {long:?}");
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
    println!(
        "found nothing: foreign topics {}/10, right city but no page {}/10",
        silent[0], silent[1]
    );
    w.teardown().await;

    assert!(audit.first >= 24 && audit.five >= 29, "{audit:?}");
    assert_eq!(titles.first, 30, "{titles:?}");
}
