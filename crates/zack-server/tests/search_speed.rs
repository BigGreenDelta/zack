//! How long the real `search` takes in a workspace with 5,000 issues and 1,000 long pages.
//! The goal is 50 ms on a quiet machine. A shared runner may be slower, so the test compares
//! with the search by words alone, measured in the same run.
mod search;
use search::{CITIES, OFFICE, World, long_pages, model, questions, say};
use sqlx::{Postgres, Transaction};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use zack_memory::meaning::{Model, READ, prepare};

const ISSUES: usize = 5_000;
const PAGES: usize = 1_000;
const GOAL: Duration = Duration::from_millis(50);
/// So many times faster than by words alone. Measured in CI: 10 to 12 times.
const FASTER: u32 = 8;

/// Writes `count` copies of the texts, each under a title of its own, with the passages
/// and vectors the server would have made. A little noise tells the vectors apart, as other
/// texts would be.
async fn copies(
    tx: &mut Transaction<'_, Postgres>,
    w: &World,
    model: &dyn Model,
    kind: &str,
    texts: &[(String, String)],
    count: usize,
) {
    let (mut content, mut vectors, mut from) = (vec![], vec![], vec![]);
    for (n, (title, body)) in texts.iter().enumerate() {
        for (text, vector) in prepare(model, title, body).unwrap() {
            content.push(text);
            vectors.push(vector.unwrap());
            from.push(n as i32);
        }
    }
    let vectors: Vec<String> = vectors.iter().map(|v| format!("{v:?}")).collect();
    let (titles, bodies): (Vec<_>, Vec<_>) = texts.iter().cloned().unzip();
    let target = match kind {
        "page" => {
            "INSERT INTO pages(workspace_id,id,slug,owner_id,author_id,scope,purpose,title,markdown)
             SELECT $1,id,'speed-'||n,$2,$2,CASE WHEN n%7=0 THEN 'private' ELSE 'workspace' END,'knowledge',title,body FROM made"
        }
        _ => {
            "INSERT INTO issues(workspace_id,id,number,creator_id,scope,title,body)
             SELECT $1,id,100000+n,$2,CASE WHEN n%7=0 THEN 'private' ELSE 'workspace' END,title,body FROM made"
        }
    };
    sqlx::query(&format!(
        r"WITH text AS (SELECT * FROM unnest($3::text[],$4::text[]) WITH ORDINALITY t(title,body,n)),
         made AS MATERIALIZED (SELECT gen_random_uuid() AS id,gen_random_uuid() AS entity,gen_random_uuid() AS doc,
                c.n,t.n-1 AS origin,t.title||' '||c.n AS title,t.body
            FROM generate_series(1,$5::int) c(n) JOIN text t ON t.n=1+c.n%cardinality($3::text[])),
         target AS ({target}),
         entity AS (INSERT INTO memory_entities(workspace_id,id,kind,object_id,display_name,canonical_ref)
            SELECT $1,entity,$6,id,title,$6||':'||id FROM made),
         doc AS (INSERT INTO search_documents(workspace_id,id,entity_id,source_rev,title,normalized_text,content_digest)
            SELECT $1,doc,entity,1,title,lower(regexp_replace(normalize(body),'\s+',' ','g')),'' FROM made)
         INSERT INTO search_passages(workspace_id,document_id,ordinal,model,content,embedding,digest)
            SELECT $1,m.doc,row_number() OVER (PARTITION BY m.doc ORDER BY p.n)-1,$7,p.content,
                l2_normalize(p.embedding::vector+(SELECT array_agg((random()-0.5)*0.01)::vector FROM generate_series(1,384) WHERE m.n>0)),
                (SELECT {READ} FROM (SELECT m.title,m.body) o)
            FROM made m JOIN unnest($8::int[],$9::text[],$10::text[]) WITH ORDINALITY p(origin,content,embedding,n) USING (origin)"
    ))
    .bind(w.ada.workspace)
    .bind(w.ada.actor)
    .bind(titles)
    .bind(bodies)
    .bind(count as i32)
    .bind(kind)
    .bind(model.name())
    .bind(from)
    .bind(content)
    .bind(vectors)
    .execute(&mut **tx)
    .await
    .unwrap();
}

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
    let mut issues = vec![];
    for (i, line) in OFFICE.lines().enumerate() {
        let [title, text, question] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("{line}")
        };
        // A question, a title and one word of it.
        asked.push(question.to_owned());
        asked.push(format!("{} {title}", CITIES[0]));
        asked.push(title.split(' ').next().unwrap().to_owned());
        for city in &CITIES[..3] {
            let text = format!("{city} — {}", text.replace("{x}", &i.to_string()));
            issues.push((format!("{city} {title}"), text));
        }
    }
    let pages: Vec<_> = long_pages().into_iter().map(|p| (p.1, p.2)).collect();
    let mut tx = w.admin.begin().await.unwrap();
    // The rows need no triggers, and none of them is about search.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await
        .unwrap();
    copies(&mut tx, &w, &model, "issue", &issues, ISSUES).await;
    copies(&mut tx, &w, &model, "page", &pages, PAGES).await;
    // Without triggers, the lookup tables are filled as migration 0022 does.
    for sql in [
        "INSERT INTO search_sources(workspace_id,kind,object_id,rev,document_rev)
            SELECT workspace_id,kind,object_id,1,1 FROM memory_entities WHERE workspace_id=$1
            ON CONFLICT DO NOTHING",
        "INSERT INTO search_postings SELECT d.workspace_id,d.id,zack_search_terms(d)
            FROM search_documents d WHERE d.workspace_id=$1",
    ] {
        sqlx::query(sql)
            .bind(w.ada.workspace)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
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
    let limit = p95("by words", &times(&w, &some).await) / FASTER;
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
    p95(
        "misspelled words",
        &times(&w, &misspelled.map(String::from)).await,
    );
    w.teardown().await;
    say(format!(
        "p95 {both:?}, limit in this run {limit:?}, goal {GOAL:?}"
    ));
    assert!(both < limit, "p95 {both:?}, limit {limit:?}");
}

/// The same workspace with and without its passages. A full scan of the bodies
/// gives the comparison time on this machine, independent of the model.
#[tokio::test(flavor = "multi_thread")]
async fn search_during_backfill_skips_unrelated_bodies() {
    let Some(model) = model() else { return };
    let w = World::new().await;
    let mut pages = Vec::new();
    for n in 0..26 {
        let mut body = match n {
            0 => "The observatory opens at noon. ",
            1 => "Библиотека открывается вечером. ",
            _ => "",
        }
        .to_string();
        for j in 0.. {
            body.push_str(&format!(
                "Route {n} stop {j} by the river. Запись о поездке в город. "
            ));
            if body.len() >= 5923 {
                body.truncate(body.floor_char_boundary(5923));
                break;
            }
        }
        pages.push((format!("Notes {n}"), body));
    }
    let mut tx = w.admin.begin().await.unwrap();
    copies(&mut tx, &w, &model, "page", &pages, 1300).await;
    // The bulk insert can fire the document trigger before its source exists.
    sqlx::query("UPDATE search_sources SET document_rev=rev WHERE workspace_id=$1 AND kind='page'")
        .bind(w.ada.workspace)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    sqlx::query("ANALYZE search_postings,search_documents,search_passages,search_sources,memory_entities,pages")
        .execute(&w.admin).await.unwrap();
    w.sql("DELETE FROM search_unread WHERE workspace_id=$1")
        .await;
    assert!(w.core.model.set(Arc::new(model)).is_ok());
    let mut medians = vec![];
    for stage in ["indexed", "waiting"] {
        if stage == "waiting" {
            w.sql("DELETE FROM search_passages WHERE workspace_id=$1")
                .await;
            w.sql("INSERT INTO search_unread SELECT d.workspace_id,d.id,now() FROM search_documents d JOIN memory_entities e ON e.workspace_id=d.workspace_id AND e.id=d.entity_id WHERE d.workspace_id=$1 AND e.kind='page'").await;
        }
        for query in ["observatory", "библиотека"] {
            let mut samples = vec![];
            for round in 0..6 {
                let start = Instant::now();
                let hits = w.ask(query).await;
                if round > 0 {
                    samples.push(start.elapsed());
                }
                assert!(!hits.is_empty());
            }
            samples.sort();
            say(format!(
                "{stage} {query}: median {:?}, samples {samples:?}",
                samples[2]
            ));
            if stage == "waiting" {
                medians.push(samples[2]);
            }
        }
    }
    // The only matches for these spellings are fuzzy. Every seventh page is private.
    for (query, expected) in [("observatroy", "observatory"), ("библотека", "библиотека")]
    {
        let hits = w.ask(query).await;
        assert!(!hits.is_empty());
        for hit in hits {
            let page = &hit["source"]["ref"].as_str().unwrap()[5..];
            let shared: bool = sqlx::query_scalar("SELECT scope='workspace' AND lower(markdown) LIKE $3 FROM pages WHERE workspace_id=$1 AND id=$2::uuid")
                .bind(w.ada.workspace).bind(page).bind(format!("%{expected}%")).fetch_one(&w.admin).await.unwrap();
            assert!(shared);
        }
    }
    let start = Instant::now();
    w.sql("SELECT sum(word_similarity('observatory',normalized_text)) FROM search_documents WHERE workspace_id=$1").await;
    let scan = start.elapsed();
    say(format!("full body scan {scan:?}"));
    w.teardown().await;
    assert!(
        medians.iter().all(|&t| t < scan / 2),
        "{medians:?} vs {scan:?}"
    );
}
