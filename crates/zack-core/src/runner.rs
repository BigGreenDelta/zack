//! Which work may start by itself on one computer.
//!
//! The server never starts anything. It says what a person gave to the calling agent, and why the
//! rest of it waits. `ready` decides whether an issue could be started at all, and this adds only
//! who said so. See docs/RUNNER.md.
use crate::access::{Viewer, db};
use crate::{Tx, issue_ready, issue_visible};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use zack_proto::{ErrorCode, Id};

/// More than this waits its turn.
const MOST: i64 = 50;

/// What one computer may start, for the agent that is signed in there.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Work {
    /// This computer may start work at all.
    pub on: bool,
    pub folders: Vec<Folder>,
    /// The most urgent first.
    pub issues: Vec<Task>,
    /// The ones the caller asked about, as far as it may still see them.
    pub known: Vec<Known>,
}
/// A folder that a person allowed for a project.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Folder {
    pub project: Id,
    pub name: String,
    pub folder: String,
    /// The project may start work.
    pub on: bool,
}
/// An issue in `todo` that belongs to this agent, in a project that may start work.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: Id,
    pub number: i64,
    pub title: String,
    pub rev: String,
    pub project: Id,
    /// Why it does not start. `None`: it may.
    pub held: Option<Held>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    /// Another issue comes first.
    Blocked,
    /// This agent still waits for an answer about it.
    Asked,
    /// No person whose word counts here assigned it and moved it to `todo`.
    Unsaid,
    /// Somebody else changed what is to be done after that person said yes.
    Changed,
    /// Another computer began it, and its files are there.
    Elsewhere,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Known {
    pub id: Id,
    pub rev: String,
    pub status: String,
    /// It still belongs to this agent, and project and folder are still allowed.
    pub mine: bool,
    /// This agent waits for an answer about it.
    pub asked: bool,
}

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
           AND r.state IN ('pending','open','pending_release','released'))"
    };
}

/// What connection $5 of the viewer may start, and how the issues in `known` stand.
pub async fn work(tx: &mut Tx<'_>, viewer: &Viewer, known: &[Id]) -> Result<Work, ErrorCode> {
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
    let folders = sqlx::query(
        "SELECT p.id,p.name,f.folder,p.starts_work AND p.archived_at IS NULL AS may FROM work_folders f
         JOIN projects p ON p.workspace_id=f.workspace_id AND p.id=f.project_id
         WHERE f.workspace_id=$1 AND f.connection_id=$2 ORDER BY p.name,p.id LIMIT 100",
    )
    .bind(viewer.workspace)
    .bind(viewer.connection)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let folders = folders.iter().map(|row| Folder {
        project: row.get("id"),
        name: row.get("name"),
        folder: row.get("folder"),
        on: row.get("may"),
    });
    let folders = folders.collect();
    let issues = if on { tasks(tx, viewer).await? } else { vec![] };
    let known = stand(tx, viewer, known).await?;
    Ok(Work {
        on,
        folders,
        issues,
        known,
    })
}

async fn tasks(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Vec<Task>, ErrorCode> {
    let rows = sqlx::query(concat!(
        "SELECT i.id,i.number,i.title,i.rev,i.project_id,",
        issue_ready!(),
        " AS ready,",
        asks!(),
        " AS asks,COALESCE(",
        persons_word!("moved"),
        " AND ",
        persons_word!("given"),
        ",false) AS said,
          EXISTS(SELECT FROM audit_events e WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id
            AND e.sync_seq>GREATEST(moved.sync_seq,given.sync_seq)
            AND e.safe_changes @? '$[*].field ? (@==\"title\" || @==\"body\" || @==\"project\" || @==\"scope\")'
            AND NOT ",
        persons_word!("e"),
        ") AS changed,
          EXISTS(SELECT FROM (SELECT e.connection_id FROM audit_events e WHERE e.workspace_id=$1
              AND e.subjects[1]='issue:'||i.id AND e.actor_id=$2
              AND e.safe_changes @> '[{\"field\":\"status\",\"after\":\"in_progress\"}]'::jsonb
              ORDER BY e.sync_seq DESC LIMIT 1) began
            JOIN connections o ON o.workspace_id=$1 AND o.id=began.connection_id AND o.id<>$5
              AND o.revoked_at IS NULL AND o.starts_work
            JOIN work_folders x ON x.workspace_id=$1 AND x.connection_id=o.id AND x.project_id=i.project_id) AS elsewhere
         FROM issues i
         JOIN projects q ON q.workspace_id=$1 AND q.id=i.project_id AND q.starts_work AND q.archived_at IS NULL
         JOIN work_folders f ON f.workspace_id=$1 AND f.connection_id=$5 AND f.project_id=i.project_id
         LEFT JOIN ",
        last_change!("status"),
        " moved ON true LEFT JOIN ",
        last_change!("assignee"),
        " given ON true
         WHERE i.workspace_id=$1 AND i.assignee_id=$2 AND i.status='todo' AND i.archived_at IS NULL AND ",
        issue_visible!(),
        " ORDER BY array_position(ARRAY['urgent','high','medium','low','none'],i.priority),i.number LIMIT $6"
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
    let task = |row: &sqlx::postgres::PgRow| {
        let is = |name: &str| row.get::<bool, _>(name);
        // The one a person can do something about comes first.
        let held = if !is("said") {
            Some(Held::Unsaid)
        } else if is("changed") {
            Some(Held::Changed)
        } else if !is("ready") {
            Some(Held::Blocked)
        } else if is("asks") {
            Some(Held::Asked)
        } else if is("elsewhere") {
            Some(Held::Elsewhere)
        } else {
            None
        };
        Task {
            id: row.get("id"),
            number: row.get("number"),
            title: row.get("title"),
            rev: row.get::<i64, _>("rev").to_string(),
            project: row.get("project_id"),
            held,
        }
    };
    Ok(rows.iter().map(task).collect())
}

async fn stand(tx: &mut Tx<'_>, viewer: &Viewer, known: &[Id]) -> Result<Vec<Known>, ErrorCode> {
    if known.is_empty() {
        return Ok(vec![]);
    }
    let rows = sqlx::query(concat!(
        "SELECT i.id,i.rev,i.status,i.archived_at IS NULL AND i.assignee_id IS NOT DISTINCT FROM $2
             AND EXISTS(SELECT FROM work_folders f JOIN projects q ON q.workspace_id=$1 AND q.id=f.project_id
               WHERE f.workspace_id=$1 AND f.connection_id=$5 AND f.project_id=i.project_id
                 AND q.starts_work AND q.archived_at IS NULL) AS mine,",
        asks!(),
        " AS asks FROM issues i WHERE i.workspace_id=$1 AND i.id=ANY($6) AND ",
        issue_visible!()
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(viewer.connection)
    .bind(known)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let known = |row: &sqlx::postgres::PgRow| Known {
        id: row.get("id"),
        rev: row.get::<i64, _>("rev").to_string(),
        status: row.get("status"),
        mine: row.get("mine"),
        asked: row.get("asks"),
    };
    Ok(rows.iter().map(known).collect())
}
