//! Loads the search model beside the running server and keeps the vectors up to date.
//! Requests are served from the first moment. Without the model they search by words.
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{broadcast::error::RecvError, watch};
use zack_core::{Core, meaning::fill};
use zack_embed::Embedder;
use zack_memory::meaning::Model;
use zack_proto::{ErrorCode, Id};

/// Where the image keeps the pinned files.
const DIR: &str = "/app/model";
/// Covers what other processes wrote. Our own writes wake the work at once.
const CHECK: Duration = Duration::from_secs(60);

pub async fn run(
    core: Arc<Core>,
    workspace: Option<Id>,
    dir: Option<String>,
    mut stopping: watch::Receiver<bool>,
) {
    let work = async {
        let Some(model) = load(&core, dir).await else {
            return;
        };
        keep(&core, workspace, model).await;
    };
    tokio::select! {
        () = work => {}
        _ = stopping.wait_for(|stop| *stop) => {}
    }
}

/// Puts the model into `core` and returns the same one for background work.
async fn load(core: &Core, dir: Option<String>) -> Option<Arc<dyn Model>> {
    if dir.as_deref() == Some("off") {
        tracing::info!("search model switched off, searching by words");
        return None;
    }
    if !core.pgvector_enabled {
        tracing::info!("no pgvector, searching by words");
        return None;
    }
    let dir = PathBuf::from(dir.unwrap_or_else(|| DIR.into()));
    let started = std::time::Instant::now();
    let loaded = tokio::task::spawn_blocking(move || Embedder::load(&dir, 2)).await;
    match loaded {
        Ok(Ok(model)) => {
            let background = Arc::new(model.beside(1));
            let _ = core.model.set(Arc::new(model));
            let ms = started.elapsed().as_millis() as u64;
            tracing::info!(ms, "search model ready");
            Some(background)
        }
        Ok(Err(why)) => {
            tracing::warn!(%why, "searching by words");
            None
        }
        Err(_) => {
            tracing::warn!("the search model failed to load, searching by words");
            None
        }
    }
}

async fn keep(core: &Core, workspace: Option<Id>, model: Arc<dyn Model>) {
    let mut hints = core.subscribe_hints();
    loop {
        match round(core, workspace, &model).await {
            // New text goes first, so look again after every few documents.
            Ok(true) => continue,
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(?error, "search vectors postponed");
                tokio::time::sleep(CHECK).await;
                continue;
            }
        }
        tokio::select! {
            hint = hints.recv() => {
                if matches!(hint, Err(RecvError::Closed)) {
                    return;
                }
                // Typing saves often. Let the text settle.
                tokio::time::sleep(Duration::from_millis(500)).await;
                hints = hints.resubscribe();
            }
            () = tokio::time::sleep(CHECK) => {}
        }
    }
}
async fn round(
    core: &Core,
    workspace: Option<Id>,
    model: &Arc<dyn Model>,
) -> Result<bool, ErrorCode> {
    let every: Vec<Id> = match workspace {
        Some(id) => vec![id],
        // Row security hides the list from the runtime login, which is why a server for
        // one workspace names it.
        None => sqlx::query_scalar("SELECT id FROM workspaces ORDER BY id")
            .fetch_all(&core.pool)
            .await
            .map_err(crate::db)?,
    };
    let mut busy = false;
    for id in every {
        busy |= fill(core, id, model, 4).await? > 0;
    }
    Ok(busy)
}
