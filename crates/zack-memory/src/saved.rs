//! A saved chat can support a published sentence without joining its audience.
//! Keep the chat out of the general object resolver and the search index.
use crate::{
    Tx,
    scope::{Viewer, object_ref},
    wire::{db, nonblank},
};
use sha2::{Digest, Sha256};
use zack_proto::{ErrorCode::*, *};

pub(crate) fn id(reference: &Ref) -> Option<Id> {
    match reference {
        Ref::Object { kind, id } if kind == "saved" => Some(*id),
        _ => None,
    }
}

pub(crate) async fn scope(tx: &mut Tx<'_>, connection: Id) -> Result<(), ErrorCode> {
    sqlx::query("SELECT set_config('zack.saved_connection',$1,true)")
        .bind(connection.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}

/// Retain PostgreSQL character positions while collapsing whitespace.
fn positions(text: &str) -> impl Iterator<Item = (usize, char)> {
    let mut space = false;
    text.chars().enumerate().filter_map(move |(i, c)| {
        let previous = space;
        space = c.is_whitespace();
        (!space || !previous).then_some((i + 1, if space { ' ' } else { c }))
    })
}

fn normalized(s: &str) -> String {
    positions(s).map(|(_, c)| c).collect()
}

/// Store a position in the transcript instead of another copy of the passage.
/// After a redaction, never substitute different words at that position.
pub(crate) async fn verify(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    chat: Id,
    quote: Option<&str>,
) -> Result<(Ref, String, Option<String>), ErrorCode> {
    scope(tx, viewer.connection).await?;
    // An identical v1 upload may have a second address. Store the live id so
    // later reads, redactions and deletions all refer to the same chat.
    let (id, date, text): (Id, Time, String) = sqlx::query_as(
        "SELECT id,coalesce(started_at,created_at),transcript FROM saved_chats
         WHERE workspace_id=$1 AND owner_id=$2 AND id=coalesce((
            SELECT split_part(target_ref,':',2)::uuid FROM migration_map
            WHERE workspace_id=$1 AND source_instance=$1::uuid::text AND source_table='source'
              AND source_id=$3::uuid::text AND target_ref LIKE 'saved:%'),$3)",
    )
    .bind(viewer.workspace)
    .bind(viewer.reader)
    .bind(chat)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(NotFound)?;
    let location = if let Some(q) = quote {
        nonblank(q)?;
        if q.chars().count() > 4000 {
            return Err(InvalidInput);
        }
        let words = normalized(q.trim());
        let haystack = normalized(&text);
        let at = haystack.find(&words).ok_or(InvalidInput)?;
        let mut span = positions(&text)
            .skip(haystack[..at].chars().count())
            .take(words.chars().count());
        let (start, _) = span.next().ok_or(InvalidInput)?;
        let length = span.last().map_or(1, |(end, _)| end - start + 1);
        Some(format!("{start}:{length}:{:x}", Sha256::digest(words)))
    } else {
        None
    };
    Ok((
        object_ref("saved", id),
        format!("Saved chat, {}", date.format("%-d %b %Y")),
        location,
    ))
}

fn passage(excerpt: &str, location: &str) -> Option<String> {
    let words = normalized(excerpt);
    (format!("{:x}", Sha256::digest(&words)) == location.rsplit_once(':')?.1).then_some(words)
}

pub(crate) async fn proof(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    version: &mut PageVersion,
) -> Result<(), ErrorCode> {
    if let Some(proof) = &mut version.evidence
        && let Some(chat) = id(&proof.source_ref)
    {
        scope(tx, viewer.connection).await?;
        let excerpt: Option<Option<String>> = sqlx::query_scalar(
            "SELECT substr(transcript,split_part($4,':',1)::int,split_part($4,':',2)::int)
             FROM saved_chats WHERE workspace_id=$1 AND owner_id=$2 AND id=$3",
        )
        .bind(viewer.workspace)
        .bind(viewer.reader)
        .bind(chat)
        .bind(&proof.quote)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if let Some(text) = excerpt {
            proof.quote = text
                .zip(proof.quote.take())
                .and_then(|(t, l)| passage(&t, &l));
        } else {
            version.evidence = None;
        }
    }
    Ok(())
}

/// The stored label is safe for everyone. The page already belongs to the reader.
pub fn neutral(fact: &mut Fact) {
    if id(&fact.source_ref).is_some() {
        fact.source_ref = object_ref("page", fact.page);
        fact.quote = None;
    }
}

/// The immutable part of a frame or receipt contains just the public citation.
/// Fill in private details from the live row after checking the caller's connection.
pub async fn citations(
    tx: &mut Tx<'_>,
    auth: AuthContext,
    facts: &mut [Fact],
) -> Result<(), ErrorCode> {
    let mut wanted = std::collections::HashMap::new();
    for fact in facts {
        neutral(fact);
        if fact
            .source
            .as_deref()
            .is_some_and(|s| s.starts_with("Saved chat, "))
            && fact.source_ref == object_ref("page", fact.page)
        {
            wanted.insert(fact.id, fact);
        }
    }
    if wanted.is_empty() {
        return Ok(());
    }
    let viewer = Viewer::load(tx, auth).await?;
    if viewer.reader.is_nil() {
        return Ok(());
    }
    scope(tx, viewer.connection).await?;
    type Row = (
        Id,
        Option<Id>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT f.id,c.id,c.title,f.quote,substr(c.transcript,
            split_part(f.quote,':',1)::int,split_part(f.quote,':',2)::int)
         FROM memory_facts f JOIN actors a ON a.workspace_id=$1 AND a.id=f.author_id
         LEFT JOIN saved_chats c ON c.workspace_id=$1 AND c.owner_id=$2
            AND c.id=split_part(f.source_ref,':',2)::uuid
         WHERE f.workspace_id=$1 AND f.id=ANY($3) AND f.source_ref LIKE 'saved:%'
            AND coalesce(a.owner_id,a.id)=$2",
    )
    .bind(viewer.workspace)
    .bind(viewer.reader)
    .bind(wanted.keys().copied().collect::<Vec<_>>())
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for (fid, chat, title, location, excerpt) in rows {
        let fact = wanted.get_mut(&fid).ok_or(Unavailable)?;
        if let Some(chat) = chat {
            fact.source_ref = object_ref("saved", chat);
            fact.source = title;
            fact.quote = excerpt.zip(location).and_then(|(t, l)| passage(&t, &l));
        } else if let Some(label) = &mut fact.source {
            label.push_str(" (chat is gone)");
        }
    }
    Ok(())
}
