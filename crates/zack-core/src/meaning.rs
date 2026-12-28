//! Questions for the server's own model, and keeping its vectors up to date.
use crate::{Core, access};
use std::{sync::Arc, time::Duration};
use tokio::{sync::Semaphore, task::spawn_blocking};
use zack_memory::meaning::{self, Model, Question};
use zack_proto::{ErrorCode, Id, SearchInput};

/// A question takes a few milliseconds. When the machine cannot keep up, the words of the
/// query answer it alone. That takes longer in a large workspace and finds less, so giving
/// up early would gain nothing.
const PATIENCE: Duration = Duration::from_millis(500);
static ASKING: Semaphore = Semaphore::const_new(8);

/// The query as the model reads it. Without one, or when it takes too long, the words decide.
pub(crate) async fn question(core: &Core, input: &SearchInput) -> Option<Question> {
    let model = core.model.get().filter(|_| core.pgvector_enabled)?.clone();
    let turn = ASKING.try_acquire().ok()?;
    let input = input.clone();
    let work = spawn_blocking(move || {
        // Held until the work ends, also when nobody waits for it any more.
        let _turn = turn;
        Question::new(&*model, &input)
    });
    match tokio::time::timeout(PATIENCE, work).await {
        Ok(Ok(question)) => question,
        _ => {
            tracing::warn!("search model too slow or failed, searched by words");
            None
        }
    }
}

/// Puts everything this model has not read on the list. Before the first `fill` of a start.
pub async fn renew(core: &Core, workspace: Id, model: &str) -> Result<(), ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(access::db)?;
    access::scope_tx(&mut tx, workspace, None).await?;
    if meaning::available(&mut tx).await? {
        meaning::renew(&mut tx, workspace, model).await?;
    }
    tx.commit().await.map_err(access::db)
}

/// Reads up to `limit` waiting documents of one workspace and returns how many there
/// were. No transaction is open while the model works, and no writer waits for it.
pub async fn fill(
    core: &Core,
    workspace: Id,
    model: &Arc<dyn Model>,
    limit: i64,
) -> Result<usize, ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(access::db)?;
    access::scope_tx(&mut tx, workspace, None).await?;
    if !meaning::available(&mut tx).await? {
        return Ok(0);
    }
    let waiting = meaning::pending(&mut tx, workspace, limit).await?;
    tx.commit().await.map_err(access::db)?;
    let count = waiting.len();
    for source in waiting {
        let started = tokio::time::Instant::now();
        let reader = model.clone();
        let (source, ready) = spawn_blocking(move || {
            let read = || meaning::prepare(&*reader, &source.title, &source.body);
            // One document the model cannot take must not end the work on all others.
            let ready = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read));
            let ready = ready.ok().flatten().unwrap_or_else(|| {
                tracing::warn!(document = %source.document, "no vectors for this text");
                meaning::unreadable()
            });
            (source, ready)
        })
        .await
        .map_err(|_| ErrorCode::Unavailable)?;
        let mut tx = core.pool.begin().await.map_err(access::db)?;
        access::scope_tx(&mut tx, workspace, None).await?;
        meaning::store(&mut tx, workspace, model.name(), &source, &ready).await?;
        tx.commit().await.map_err(access::db)?;
        // Half of one core at most, however long the text was, so a backfill is never felt.
        tokio::time::sleep(started.elapsed()).await;
    }
    Ok(count)
}
