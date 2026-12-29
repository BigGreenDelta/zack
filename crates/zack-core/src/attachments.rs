//! Files on issues and questions. A file has no audience of its own: whoever may see what it hangs on
//! may fetch it, asked anew each time. It never changes, so sending it twice is no second one.

use crate::access::{Viewer, db, json, object, visible};
use crate::sync::{Audience, Frame, publish};
use crate::{Core, Tx, index, issues, requests};
use sqlx::Row;
use zack_proto::{ErrorCode::*, *};

/// Bytes of one file.
pub const MOST: usize = 25 * 1024 * 1024;
/// All files of a workspace together. They are rows of the database, and its disk has an end.
const ROOM: i64 = 4 * 1024 * 1024 * 1024;
/// Files on one issue or question.
const MANY: i64 = 50;

/// What Zack takes, by the ending of the name.
const KINDS: [(&str, &str); 18] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("mp4", "video/mp4"),
    ("webm", "video/webm"),
    ("mov", "video/quicktime"),
    ("m4a", "audio/mp4"),
    ("mp3", "audio/mpeg"),
    ("pdf", "application/pdf"),
    ("zip", "application/zip"),
    ("json", "application/json"),
    ("csv", "text/csv; charset=utf-8"),
    ("md", "text/markdown; charset=utf-8"),
    ("txt", "text/plain; charset=utf-8"),
    ("log", "text/plain; charset=utf-8"),
    ("diff", "text/plain; charset=utf-8"),
];
/// The media type of a file with this name. `None` when Zack does not take it.
pub fn kind(name: &str) -> Option<&'static str> {
    let end = name.rsplit_once('.')?.1.to_ascii_lowercase();
    KINDS.iter().find(|k| k.0 == end).map(|k| k.1)
}
/// A name and not a path, short enough for every disk.
pub fn is_name(name: &str) -> bool {
    let bad = |c: char| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    };
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && !name.contains(bad)
        && !zack_proto::card::deceives(name)
}

/// What a file can hang on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    Issue(Id),
    Request(Id),
}
impl Subject {
    pub fn parse(kind: &str, id: Id) -> Option<Self> {
        match kind {
            "issue" => Some(Self::Issue(id)),
            "request" => Some(Self::Request(id)),
            _ => None,
        }
    }
    fn parts(self) -> (&'static str, Id) {
        match self {
            Self::Issue(id) => ("issue", id),
            Self::Request(id) => ("request", id),
        }
    }
}

pub struct New<'a> {
    pub id: Id,
    pub on: Subject,
    pub name: &'a str,
    pub data: &'a [u8],
}

fn attachment(row: &sqlx::postgres::PgRow) -> Result<Attachment, ErrorCode> {
    Ok(Attachment {
        id: row.get("id"),
        name: row.get("name"),
        mime: row.get("mime"),
        size: u32::try_from(row.get::<i32, _>("size")).map_err(|_| Unavailable)?,
        by: row.get("created_by"),
        at: row.get("created_at"),
    })
}
/// The files of one record, oldest first. The caller has already asked who is reading.
pub async fn of(tx: &mut Tx<'_>, workspace: Id, on: Subject) -> Result<Vec<Attachment>, ErrorCode> {
    let (kind, id) = on.parts();
    let rows = sqlx::query(&format!(
        "SELECT f.id,f.name,f.mime,f.size,f.created_by,f.created_at FROM attachments a
         JOIN files f ON f.workspace_id=a.workspace_id AND f.id=a.file_id AND f.deleted_at IS NULL
         WHERE a.workspace_id=$1 AND a.{kind}_id=$2 ORDER BY f.created_at,f.id"
    ))
    .bind(workspace)
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    rows.iter().map(attachment).collect()
}
/// Whether this viewer may read the files of the record. An open handoff shows strangers only what it
/// needs, and its files are not part of that.
async fn readable(tx: &mut Tx<'_>, viewer: &Viewer, on: Subject) -> Result<bool, ErrorCode> {
    let (kind, id) = on.parts();
    if !visible(tx, viewer, kind, id).await? {
        return Ok(false);
    }
    Ok(match on {
        Subject::Issue(_) => true,
        Subject::Request(_) => requests::requests(tx, viewer, &[id])
            .await?
            .first()
            .is_some_and(|r| !matches!(r.body, RequestBody::Restricted { .. })),
    })
}

/// Tells everybody who sees the record that its files changed, and the message in Slack that shows it.
async fn told(
    tx: &mut Tx<'_>,
    who: AuthContext,
    on: Subject,
    change: (Option<&Attachment>, Option<&Attachment>),
) -> Result<(), ErrorCode> {
    let (kind, id) = on.parts();
    let subject = object(kind, id);
    let named = |f: Option<&Attachment>| f.map(|f| json(&f.name)).transpose();
    let mut frame = Frame::default();
    let (rev, audience, issue) = match on {
        Subject::Issue(_) => {
            let viewer = Viewer::load(tx, who).await?;
            let held = issues::lock(tx, &viewer, id).await?;
            (held.issue.rev, held.audience(), Some(held.issue))
        }
        Subject::Request(_) => {
            let rev: i64 =
                sqlx::query_scalar("SELECT rev FROM requests WHERE workspace_id=$1 AND id=$2")
                    .bind(who.workspace)
                    .bind(id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(db)?;
            let audience: Audience = requests::audience(tx, who.workspace, id).await?;
            (Rev::new(rev)?, audience, None)
        }
    };
    let change = Change {
        subject: subject.clone(),
        field: "file".into(),
        before: named(change.0)?,
        after: named(change.1)?,
    };
    let op = format!("{kind}.file");
    let event = frame.event(&op, vec![subject], vec![change], false, audience.clone());
    frame.follow(kind, id, rev, audience);
    frame.stage(tx, who).await?;
    match issue {
        Some(issue) => index::announce_issue(tx, who.workspace, event, "issue.file", &issue).await,
        None => index::announce_request(tx, who.workspace, event, id, None).await,
    }
}

/// Keeps a file. The same one again is the answer to a reply that got lost.
pub async fn add(core: &Core, who: AuthContext, new: New<'_>) -> Result<Attachment, ErrorCode> {
    let mime = kind(new.name).filter(|_| is_name(new.name));
    let mime = mime.ok_or(InvalidInput)?;
    if new.data.is_empty() || new.data.len() > MOST {
        return Err(TooLarge);
    }
    let (mut tx, _) = core.write(who).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let (kind, id) = new.on.parts();
    if !readable(&mut tx, &viewer, new.on).await? {
        return Err(NotFound);
    }
    let held: Option<bool> = sqlx::query_scalar(&format!(
        "SELECT f.created_by=$3 AND f.name=$4 AND f.data=$5 AND a.{kind}_id IS NOT DISTINCT FROM $6 FROM files f
         LEFT JOIN attachments a ON a.workspace_id=f.workspace_id AND a.file_id=f.id WHERE f.workspace_id=$1 AND f.id=$2"
    ))
    .bind(who.workspace)
    .bind(new.id)
    .bind(who.actor)
    .bind(new.name)
    .bind(new.data)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let files = of(&mut tx, who.workspace, new.on).await?;
    match held {
        Some(true) => {
            return files
                .into_iter()
                .find(|f| f.id == new.id)
                .ok_or(Unavailable);
        }
        Some(false) => return Err(IdempotencyConflict),
        None => {}
    }
    if let Subject::Request(id) = new.on {
        // A file that comes after the answer would look like a part of it.
        let open: bool = sqlx::query_scalar(
            "SELECT state IN ('pending','open','pending_release','released','fallback') FROM requests
             WHERE workspace_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(who.workspace)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
        if !open {
            return Err(InvalidTransition);
        }
    }
    let used: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(size::bigint),0)::bigint FROM files WHERE workspace_id=$1 AND deleted_at IS NULL",
    )
    .bind(who.workspace)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    if used + new.data.len() as i64 > ROOM || files.len() as i64 >= MANY {
        return Err(TooLarge);
    }
    let row = sqlx::query(
        "INSERT INTO files(workspace_id,id,name,mime,size,data,created_by) VALUES($1,$2,$3,$4,$5,$6,$7)
         RETURNING id,name,mime,size,created_by,created_at",
    )
    .bind(who.workspace)
    .bind(new.id)
    .bind(new.name)
    .bind(mime)
    .bind(new.data.len() as i32)
    .bind(new.data)
    .bind(who.actor)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    let saved = attachment(&row)?;
    sqlx::query(&format!(
        "INSERT INTO attachments(workspace_id,file_id,{kind}_id) VALUES($1,$2,$3)"
    ))
    .bind(who.workspace)
    .bind(new.id)
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    told(&mut tx, who, new.on, (None, Some(&saved))).await?;
    let (_, hint) = publish(&mut tx, who, &new.id.to_string()).await?;
    tx.commit().await.map_err(db)?;
    core.publish_hint(hint);
    Ok(saved)
}

/// What a file hangs on, for a viewer who may read it.
async fn place(tx: &mut Tx<'_>, viewer: &Viewer, id: Id) -> Result<Subject, ErrorCode> {
    let found: Option<(Option<Id>, Option<Id>)> = sqlx::query_as(
        "SELECT issue_id,request_id FROM attachments WHERE workspace_id=$1 AND file_id=$2",
    )
    .bind(viewer.workspace)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let on = match found.ok_or(NotFound)? {
        (Some(issue), _) => Subject::Issue(issue),
        (_, Some(request)) => Subject::Request(request),
        _ => return Err(NotFound),
    };
    if !readable(tx, viewer, on).await? {
        return Err(NotFound);
    }
    Ok(on)
}

/// Name, media type and bytes of a file this viewer may read.
pub async fn read(
    core: &Core,
    who: AuthContext,
    id: Id,
) -> Result<(String, String, Vec<u8>), ErrorCode> {
    let mut tx = core.read(who).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    place(&mut tx, &viewer, id).await?;
    sqlx::query_as(
        "SELECT name,mime,data FROM files WHERE workspace_id=$1 AND id=$2 AND deleted_at IS NULL",
    )
    .bind(who.workspace)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(NotFound)
}

/// Whoever added a file takes it away again. A person may take away what an agent added.
pub async fn remove(core: &Core, who: AuthContext, id: Id) -> Result<(), ErrorCode> {
    let (mut tx, _) = core.write(who).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let on = place(&mut tx, &viewer, id).await?;
    let files = of(&mut tx, who.workspace, on).await?;
    let file = files.iter().find(|f| f.id == id).ok_or(NotFound)?;
    let mine: bool = sqlx::query_scalar(
        "SELECT id=$3 OR ($4 AND kind='agent') FROM actors WHERE workspace_id=$1 AND id=$2",
    )
    .bind(who.workspace)
    .bind(file.by)
    .bind(viewer.actor)
    .bind(viewer.human)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    if !mine {
        return Err(Forbidden);
    }
    sqlx::query("DELETE FROM attachments WHERE workspace_id=$1 AND file_id=$2")
        .bind(who.workspace)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    told(&mut tx, who, on, (Some(file), None)).await?;
    let (_, hint) = publish(&mut tx, who, &uuid::Uuid::new_v4().to_string()).await?;
    tx.commit().await.map_err(db)?;
    core.publish_hint(hint);
    Ok(())
}
