//! What the agents of a person do right now.
//!
//! A computer tells it for its own sessions, and only the person the agent belongs to and the agent
//! itself read it. It stays out of the replica rows, which go to everybody, and changes no revision:
//! nobody is woken, and the log of changes does not grow.
use crate::access::{Get, Viewer, db};
use crate::auth::STALE_SECONDS;
use crate::{Tx, issue_live, issue_visible};
use sqlx::Row;
use zack_proto::{
    ErrorCode, Id, Time,
    now::{Did, Doing, Heard, Live, Now, SESSIONS, Told},
};

/// Longer than this ago says no more than this.
const AGES: u32 = 30 * 24 * 3600;

/// Notes that these sessions of the calling connection are still there, and what they do. One row of
/// each is all that changes: no lock on the workspace, no receipt, no number in the log. Returns those
/// that the server has as open.
pub async fn tell(tx: &mut Tx<'_>, viewer: &Viewer, told: &Told) -> Result<Heard, ErrorCode> {
    let plain = |did: &Did| did.doing.as_ref().is_none_or(Doing::plain);
    if viewer.human || told.sessions.len() > SESSIONS || !told.sessions.iter().all(plain) {
        return Err(ErrorCode::InvalidInput);
    }
    let (mut ids, mut verbs, mut objects, mut ages) = (vec![], vec![], vec![], vec![]);
    for s in &told.sessions {
        ids.push(s.session);
        verbs.push(s.doing.as_ref().map(|d| d.verb.code()));
        objects.push(s.doing.as_ref().and_then(|d| d.object.as_deref()));
        ages.push(s.ago.map(|ago| ago.min(AGES) as i32));
    }
    let known = sqlx::query_scalar(
        "UPDATE agent_sessions s SET last_seen=clock_timestamp(),doing_verb=n.verb,doing_object=n.object,
           sign_at=clock_timestamp()-make_interval(secs=>n.ago)
         FROM unnest($3::uuid[],$4::text[],$5::text[],$6::int[]) AS n(session,verb,object,ago)
         WHERE s.workspace_id=$1 AND s.connection_id=$2 AND s.session_id=n.session AND s.archived_at IS NULL
           AND s.listener AND s.last_seen>clock_timestamp()-make_interval(secs=>$7)
         RETURNING s.session_id",
    )
    .bind(viewer.workspace)
    .bind(viewer.connection)
    .bind(ids)
    .bind(verbs)
    .bind(objects)
    .bind(ages)
    .bind(STALE_SECONDS as f64)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(Heard { known })
}

/// A session with the words for a page that has no replica beside it.
pub struct Shown {
    pub live: Live,
    pub agent: String,
    pub machine: String,
    pub issue: Option<(i64, String)>,
    pub project: Option<String>,
}

/// The sessions that are open right now: the caller's own, or for a person those of their agents.
/// A computer that only waits for work beats under the id of its connection and is no session.
pub async fn shown(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<(Time, Vec<Shown>), ErrorCode> {
    let at = crate::access::now(tx).await?;
    let rows = sqlx::query(concat!(
        "SELECT s.id,s.state,s.doing_verb,s.doing_object,s.sign_at,a.id AS actor,a.name AS agent,c.device_label,
                i.id AS issue,i.number,i.title,p.name AS project
         FROM agent_sessions s
         JOIN connections c ON c.workspace_id=s.workspace_id AND c.id=s.connection_id
         JOIN actors a ON a.workspace_id=s.workspace_id AND a.id=c.actor_id
         LEFT JOIN issues i ON i.workspace_id=s.workspace_id AND i.id=s.issue_id
           AND i.status NOT IN ('done','canceled') AND ", issue_live!(), " AND ", issue_visible!(),
        " LEFT JOIN projects p ON p.workspace_id=i.workspace_id AND p.id=i.project_id
         WHERE s.workspace_id=$1 AND s.archived_at IS NULL AND c.revoked_at IS NULL
           AND a.kind='agent' AND a.enabled AND a.archived_at IS NULL AND (a.id=$2 OR a.owner_id=$2)
           AND s.listener AND s.last_seen>clock_timestamp()-make_interval(secs=>$5)
           AND s.session_id<>s.connection_id
         ORDER BY s.created_at,s.id LIMIT 200"
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(STALE_SECONDS as f64)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let one = |row: &sqlx::postgres::PgRow| {
        let verb: Option<String> = row.get("doing_verb");
        let doing = match verb {
            Some(_) => Some(Doing {
                verb: row.code("doing_verb")?,
                object: row.get("doing_object"),
            }),
            None => None,
        };
        let issue: Option<Id> = row.get("issue");
        Ok(Shown {
            live: Live {
                session: row.get("id"),
                actor: row.get("actor"),
                issue,
                state: row.code("state")?,
                doing,
                sign: row.get("sign_at"),
            },
            agent: row.get("agent"),
            machine: row.get("device_label"),
            issue: issue.map(|_| (row.get("number"), row.get("title"))),
            project: row.get("project"),
        })
    };
    let all = rows.iter().map(one).collect::<Result<_, ErrorCode>>()?;
    Ok((at, all))
}
pub async fn now(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Now, ErrorCode> {
    let (at, all) = shown(tx, viewer).await?;
    Ok(Now {
        at,
        sessions: all.into_iter().map(|s| s.live).collect(),
    })
}
