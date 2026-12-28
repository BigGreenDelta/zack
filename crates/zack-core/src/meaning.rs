//! Search with the server's own model, and keeping its vectors up to date.
use crate::{Core, Output, Principal, access};
use std::{sync::Arc, time::Duration};
use tokio::{sync::Semaphore, task::spawn_blocking};
use zack_memory::meaning::{self, Model, Question};
use zack_proto::{ErrorCode, Id, SearchInput};

/// A question takes a few milliseconds. When the machine cannot keep up, the words of the
/// query answer it alone. That takes longer in a large workspace and finds less, so giving
/// up early would gain nothing.
const PATIENCE: Duration = Duration::from_millis(500);
static ASKING: Semaphore = Semaphore::const_new(8);

pub(crate) async fn search(
    core: &Core,
    p: Principal,
    input: Box<SearchInput>,
) -> Result<Output, ErrorCode> {
    let question = question(core, &input).await;
    let _slot = crate::read_slot().await;
    let mut tx = core.read(p).await?;
    // A revoked connection reads nothing, whatever the operation checks itself.
    access::Viewer::load(&mut tx, p).await?;
    let vectors = core.pgvector_enabled;
    let found =
        zack_memory::search::search_with(&mut tx, p, vectors, *input, question.as_ref()).await?;
    tx.commit().await.map_err(access::db)?;
    Ok(Output::Public(access::json(&found)?))
}

async fn question(core: &Core, input: &SearchInput) -> Option<Question> {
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
    let waiting = meaning::pending(&mut tx, workspace, model.name(), limit).await?;
    tx.commit().await.map_err(access::db)?;
    let count = waiting.len();
    for source in waiting {
        let started = tokio::time::Instant::now();
        let reader = model.clone();
        let (source, ready) = spawn_blocking(move || {
            let read = || meaning::prepare(&*reader, &source);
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
        // Half of one core at most, so a backfill is never felt.
        tokio::time::sleep(started.elapsed().min(Duration::from_secs(1))).await;
    }
    Ok(count)
}
