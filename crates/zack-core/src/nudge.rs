//! A person's word to a session of their own agent, see `zack_proto::nudge`.
use crate::access::{Viewer, db};
use crate::auth::STALE_SECONDS;
use crate::{Tx, issue_visible};
use sqlx::Row;
use zack_proto::{
    ErrorCode, Id,
    nudge::{FRESH, Nudge, Said, Taken},
};

/// Leaves it for the computer of the session. `false` if no computer would take it now. A session of
/// somebody else's agent is not found.
pub async fn say(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    session: Id,
    nudge: Nudge,
) -> Result<bool, ErrorCode> {
    if !viewer.human {
        return Err(ErrorCode::Forbidden);
    }
    let reached: Option<bool> = sqlx::query_scalar(
        "SELECT s.listener AND s.last_seen>clock_timestamp()-make_interval(secs=>$4)
         FROM agent_sessions s
         JOIN connections c ON c.workspace_id=s.workspace_id AND c.id=s.connection_id
         JOIN actors a ON a.workspace_id=s.workspace_id AND a.id=c.actor_id
         WHERE s.workspace_id=$1 AND s.id=$2 AND s.archived_at IS NULL AND c.revoked_at IS NULL
           AND a.kind='agent' AND a.enabled AND a.owner_id=$3",
    )
    .bind(viewer.workspace)
    .bind(session)
    .bind(viewer.actor)
    .bind(STALE_SECONDS as f64)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if !reached.ok_or(ErrorCode::NotFound)? {
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO session_nudges(workspace_id,session_row,actor_id,nudge) VALUES ($1,$2,$3,$4)
         ON CONFLICT (workspace_id,session_row)
         DO UPDATE SET actor_id=$3,nudge=$4,created_at=clock_timestamp()",
    )
    .bind(viewer.workspace)
    .bind(session)
    .bind(viewer.actor)
    .bind(nudge.code())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(true)
}

/// Everything said to sessions of the calling connection. Whoever takes it has to pass it on.
pub async fn take(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Taken, ErrorCode> {
    let rows = sqlx::query(concat!(
        "WITH gone AS (DELETE FROM session_nudges n USING agent_sessions s
            WHERE n.workspace_id=$1 AND s.workspace_id=$1 AND s.id=n.session_row AND s.connection_id=$5
            RETURNING s.session_id,s.issue_id,n.nudge,n.created_at)
         SELECT g.session_id,g.nudge,i.id AS issue FROM gone g
         LEFT JOIN issues i ON i.workspace_id=$1 AND i.id=g.issue_id AND ", issue_visible!(),
        " WHERE g.created_at>clock_timestamp()-make_interval(mins=>$6) ORDER BY g.created_at"
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(viewer.connection)
    .bind(FRESH)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let one = |row: &sqlx::postgres::PgRow| Said {
        session: row.get("session_id"),
        nudge: match row.get("nudge") {
            "stop" => Nudge::Stop,
            _ => Nudge::Ask,
        },
        issue: row.get("issue"),
    };
    Ok(Taken {
        nudges: rows.iter().map(one).collect(),
    })
}
