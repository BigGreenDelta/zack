//! Scrub the original in memory. No SQL parameter, event or result needs the passages.
use super::*;
use zeroize::Zeroizing;

pub(crate) async fn redact(
    tx: &mut Tx<'_>,
    auth: Principal,
    input: SavedRedactInput,
) -> Result<SavedRedactOutput, ErrorCode> {
    let viewer = reader(tx, auth).await?;
    let (rev, text, note, title): (i64, String, Option<String>, String) = sqlx::query_as(
        "SELECT rev,transcript,note,title FROM saved_chats
         WHERE workspace_id=$1 AND owner_id=$2 AND id=$3 FOR UPDATE",
    )
    .bind(auth.workspace)
    .bind(viewer.reader())
    .bind(input.id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(NotFound)?;
    if rev != input.expected.get() {
        return Err(StaleRevision);
    }
    let mut scrubber = scrub::Scrubber::new(
        input
            .passages
            .iter()
            .map(|s| Zeroizing::new(s.expose().as_bytes().to_vec()))
            .collect(),
    );
    let mut replace = |text: String| scrubber.replace_text(&Zeroizing::new(text), "[removed]");
    let (text, transcript_count) = replace(text);
    let (title, title_count) = replace(title);
    let (note, note_count) = match note {
        Some(note) => {
            let (clean, count) = replace(note);
            (Some(clean), count)
        }
        None => (None, 0),
    };
    // The digest still describes the original. An upload retry must find this row.
    sqlx::query(
        "UPDATE saved_chats SET transcript=$4,note=$5,title=$6,rev=rev+1,updated_at=now()
         WHERE workspace_id=$1 AND owner_id=$2 AND id=$3",
    )
    .bind(auth.workspace)
    .bind(viewer.reader())
    .bind(input.id)
    .bind(text)
    .bind(note)
    .bind(title)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if transcript_count + title_count > 0 {
        let cited: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM memory_facts WHERE workspace_id=$1 AND source_ref=$2)",
        )
        .bind(auth.workspace)
        .bind(format!("saved:{}", input.id))
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        if cited {
            crate::sync::bump_epoch(tx, auth.workspace).await?;
        }
    }
    record(tx, auth, viewer.owner, "saved.redact").await?;
    Ok(SavedRedactOutput {
        transcript: transcript_count,
        note: note_count,
        title: title_count,
    })
}
