//! The server reads new and changed text by itself, after the write and without being asked.
#![cfg(feature = "search-model")]
mod search;
use search::{World, model};
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use zack_embed::NAME;
use zack_proto::Id;

/// Names of the models whose vectors the workspace has.
async fn models(w: &World) -> Vec<String> {
    sqlx::query_scalar("SELECT DISTINCT model FROM search_passages WHERE workspace_id=$1")
        .bind(w.ada.workspace)
        .fetch_all(&w.admin)
        .await
        .unwrap()
}
async fn finds(w: &World, question: &str, page: &str, shown: &str) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let hits = w.ask(question).await;
        let hit = hits.iter().find(|h| h["source"]["ref"] == page);
        if hit.is_some_and(|h| h["excerpt"].as_str().unwrap().contains(shown)) {
            return;
        }
        assert!(Instant::now() < end, "{question}: {hits:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_reads_text_after_it_was_written() {
    if model().is_none() {
        return;
    }
    let w = World::new().await;
    // Written before the server starts, by an older model.
    let old = w
        .page("workspace", "Parken", "Hinter dem Haus stehen zwölf Autos.")
        .await;
    let old_id: Id = old.trim_start_matches("page:").parse().unwrap();
    let written = sqlx::query(
        "INSERT INTO search_passages(workspace_id,document_id,ordinal,model,content,embedding)
         SELECT $1,d.id,0,'older/1','old',('['||repeat('1,',383)||'1]')::vector
         FROM search_documents d JOIN memory_entities e ON e.workspace_id=$1 AND e.id=d.entity_id
         WHERE d.workspace_id=$1 AND e.object_id=$2",
    )
    .bind(w.ada.workspace)
    .bind(old_id)
    .execute(&w.admin)
    .await
    .unwrap();
    assert_eq!(written.rows_affected(), 1);
    // As a server without this list left it.
    w.sql("DELETE FROM search_unread WHERE workspace_id=$1")
        .await;

    // Without the files the work ends at once and search goes on by words.
    let (stop, stopping) = watch::channel(false);
    let run = |dir: String, stopping: &watch::Receiver<bool>| {
        let workspace = Some(w.ada.workspace);
        zack_server::meaning::run(w.core.clone(), workspace, Some(dir), stopping.clone())
    };
    run("/nowhere".into(), &stopping).await;
    run("off".into(), &stopping).await;
    assert!(w.core.model.get().is_none());
    finds(&w, "Autos", &old, "Autos").await;
    assert_eq!(models(&w).await, ["older/1"]);

    let dir = std::env::var("ZACK_SEARCH_MODEL_DIR").unwrap();
    let work = tokio::spawn(run(dir, &stopping));
    finds(&w, "Where can I park my car?", &old, "Autos").await;
    assert_eq!(models(&w).await, [NAME], "vectors of an older model stayed");

    let id = Id::new_v4();
    let page = format!("page:{id}");
    let save = |rev: &str, text: &str| {
        json!({"id":id,"expected":rev,"slug":format!("p-{id}"),"title":"Kantine","markdown":text,
               "purpose":"knowledge","scope":"workspace"})
    };
    let question = "How much does lunch cost?";
    w.call(
        w.ada,
        "page.save",
        save("0", "Ein Mittagessen kostet 7 Euro."),
    )
    .await;
    finds(&w, question, &page, "7 Euro").await;
    w.call(
        w.ada,
        "page.save",
        save("1", "Ein Mittagessen kostet 9 Euro."),
    )
    .await;
    finds(&w, question, &page, "9 Euro").await;

    stop.send(true).unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(10), work).await;
    ended.expect("the work ends with the server").unwrap();
    w.teardown().await;
}
