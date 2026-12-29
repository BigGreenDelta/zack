//! Which work may start by itself on one computer.
//!
//! The server never starts anything. It says what a person gave to the calling agent. `ready` decides whether an issue could be started at all, and this adds only
//! who said so. See docs/RUNNER.md.
use crate::access::{Viewer, db};
use crate::{Tx, issue_ready, issue_visible};
use sqlx::Row;
use zack_proto::{
    ErrorCode, Id,
    runner::{Known, Task, Work},
};

/// More than this waits its turn.
const MOST: i64 = 50;

/// Whether the event with this alias is the word of a person that counts for agent $2 of person $3.
/// An API token and a connected service write in the name of a person too, but no person is there.
macro_rules! persons_word {
    ($e:literal) => {
        concat!(
            "EXISTS(SELECT FROM actors h JOIN connections hc ON hc.workspace_id=h.workspace_id AND hc.actor_id=h.id
               WHERE h.workspace_id=$1 AND h.id=", $e, ".actor_id AND hc.id=", $e, ".connection_id
                 AND h.kind='human' AND h.enabled AND hc.client_id IN ('zack-app','zack-web','slack-action')
                 AND (h.id=$3 OR (SELECT g.policy->>'work_from' FROM actors g WHERE g.workspace_id=$1 AND g.id=$2)='anyone'))"
        )
    };
}
/// The newest event that set this field of issue alias `i`.
macro_rules! last_change {
    ($field:literal) => {
        concat!(
            "LATERAL (SELECT e.actor_id,e.connection_id,e.sync_seq FROM audit_events e
               WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id
                 AND e.safe_changes @> '[{\"field\":\"",
            $field,
            "\"}]'::jsonb
               ORDER BY e.sync_seq DESC LIMIT 1)"
        )
    };
}
/// Whether agent $2 waits for an answer about issue alias `i`.
macro_rules! asks {
    () => {
        "EXISTS(SELECT FROM requests r WHERE r.workspace_id=$1 AND r.issue_id=i.id AND r.requester_id=$2
           AND r.body->>'notice' IS DISTINCT FROM 'true' AND r.state IN ('pending','open','pending_release','released'))"
    };
}

/// The last time agent $2 began issue alias `i`.
macro_rules! began {
    () => {
        "LATERAL (SELECT e.connection_id,e.sync_seq FROM audit_events e
           WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id AND e.actor_id=$2
             AND e.safe_changes @> '[{\"field\":\"status\",\"after\":\"in_progress\"}]'::jsonb
           ORDER BY e.sync_seq DESC LIMIT 1) began ON true"
    };
}
/// Whether anybody but a person whose word counts changed what is to be done since this event.
macro_rules! changed {
    ($since:literal) => {
        concat!(
            "EXISTS(SELECT FROM audit_events e WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id
               AND e.sync_seq>", $since, "
               AND e.safe_changes @? '$[*].field ? (@==\"title\" || @==\"body\" || @==\"project\" || @==\"scope\")'
               AND NOT ", persons_word!("e"), ")"
        )
    };
}

/// What connection $5 of the viewer may start, and how the issue in `known` stands.
pub async fn work(tx: &mut Tx<'_>, viewer: &Viewer, known: Option<Id>) -> Result<Work, ErrorCode> {
    if viewer.human {
        return Err(ErrorCode::Forbidden);
    }
    let on: bool =
        sqlx::query_scalar("SELECT starts_work FROM connections WHERE workspace_id=$1 AND id=$2")
            .bind(viewer.workspace)
            .bind(viewer.connection)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    let issues = if on { tasks(tx, viewer).await? } else { vec![] };
    let known = stand(tx, viewer, known, on).await?;
    Ok(Work { on, issues, known })
}
/// Whether this agent starts by itself on this computer. Then a person accepts all it finishes there.
pub(crate) async fn starts(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM work_folders WHERE workspace_id=$1 AND connection_id=$2)",
    )
    .bind(viewer.workspace)
    .bind(viewer.connection)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

async fn tasks(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Vec<Task>, ErrorCode> {
    let rows = sqlx::query(concat!(
        "SELECT i.id,i.number,i.rev,i.project_id,f.folder FROM issues i
         JOIN projects q ON q.workspace_id=$1 AND q.id=i.project_id AND q.starts_work
         JOIN work_folders f ON f.workspace_id=$1 AND f.connection_id=$5 AND f.project_id=i.project_id
         JOIN ",
        last_change!("status"),
        " moved ON true JOIN ",
        last_change!("assignee"),
        " given ON true LEFT JOIN ",
        began!(),
        " WHERE i.workspace_id=$1 AND i.assignee_id=$2 AND ",
        issue_ready!(),
        " AND ",
        issue_visible!(),
        " AND ",
        persons_word!("moved"),
        " AND ",
        persons_word!("given"),
        " AND NOT ",
        changed!("GREATEST(moved.sync_seq,given.sync_seq)"),
        " AND NOT ",
        asks!(),
        // Its files are on the computer that began it, as long as that one starts work.
        " AND NOT EXISTS(SELECT FROM connections o JOIN work_folders x ON x.workspace_id=$1 AND x.connection_id=o.id
              WHERE o.workspace_id=$1 AND o.id=began.connection_id AND o.id<>$5 AND o.revoked_at IS NULL
                AND o.starts_work AND x.project_id=i.project_id)
         ORDER BY array_position(ARRAY['urgent','high','medium','low','none'],i.priority),COALESCE(NULLIF(i.position,0),i.number),i.number LIMIT $6"
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(viewer.connection)
    .bind(MOST)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let task = |row: &sqlx::postgres::PgRow| Task {
        id: row.get("id"),
        number: row.get("number"),
        rev: row.get::<i64, _>("rev").to_string(),
        project: row.get("project_id"),
        folder: row.get("folder"),
    };
    Ok(rows.iter().map(task).collect())
}

async fn stand(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    known: Option<Id>,
    on: bool,
) -> Result<Option<Known>, ErrorCode> {
    let row = sqlx::query(concat!(
        "SELECT i.status,i.archived_at IS NULL AND i.assignee_id IS NOT DISTINCT FROM $2
             AND began.connection_id IS NOT DISTINCT FROM $5 AS mine,
           (SELECT f.folder FROM work_folders f JOIN projects q ON q.workspace_id=$1 AND q.id=f.project_id
             WHERE f.workspace_id=$1 AND f.connection_id=$5 AND f.project_id=i.project_id
               AND q.starts_work AND q.archived_at IS NULL) AS folder,",
        changed!("began.sync_seq"),
        " AS changed,",
        asks!(),
        " AS asks FROM issues i LEFT JOIN ",
        began!(),
        " WHERE i.workspace_id=$1 AND i.id=$6 AND ",
        issue_visible!()
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(viewer.connection)
    .bind(known)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    Ok(row.map(|row| Known {
        status: row.get("status"),
        mine: row.get("mine"),
        folder: row.get::<Option<_>, _>("folder").filter(|_| on),
        changed: row.get("changed"),
        asked: row.get("asks"),
    }))
}
