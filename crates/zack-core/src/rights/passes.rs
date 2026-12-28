//! Who may reach what: machines, visits, services, shelves and screens.
//!
//! [`pass`] is the only place that answers. Without a pass the answer is the one for something that
//! does not exist, so nobody learns what is there. Only a person gives a pass. What is new belongs
//! to nobody until somebody gives the first one, usually to themself with their agents.
use crate::Tx;
use crate::access::{Get, db, wire};
use chrono::SubsecRound;
use sqlx::Row;
use zack_proto::{ErrorCode::*, *};

/// The pass that lets somebody through right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    pub id: Id,
    pub object: Id,
    /// Only this part of the object. `None` is all of it.
    pub scope: Option<String>,
    pub level: Level,
    pub until: Option<Time>,
    pub issue: Option<Id>,
}
/// What a person gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Give<'a> {
    pub object: PassObject,
    pub scope: Option<&'a str>,
    pub to: PassTo,
    pub level: Level,
    /// `None` is for ever.
    pub until: Option<Time>,
    /// The pass ends when this issue does.
    pub issue: Option<Id>,
    /// The pass that the giver has and gives on. Without it, whoever calls has made sure that the
    /// object is the giver's own.
    pub parent: Option<Id>,
    /// What the person read when they said yes.
    pub decision: &'a str,
}
/// A pass as its page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    pub id: Id,
    pub object: PassObject,
    pub scope: Option<String>,
    pub to: PassTo,
    pub level: Level,
    pub until: Option<Time>,
    pub issue: Option<Id>,
    pub given_by: Id,
    pub given_at: Time,
}

/// Every open pass of the actor $2 for a kind of object $3.
const HELD: &str = "SELECT p.id,p.object_id,p.scope_ref,p.level,p.until,p.issue_id,
       array_position(ARRAY['ask','look','work'],p.level) AS reach FROM passes p
     WHERE p.workspace_id=$1 AND p.object_kind=$3 AND p.ended_at IS NULL AND zack_pass_opens(p,$2)";

fn held(row: &sqlx::postgres::PgRow) -> Result<Pass, ErrorCode> {
    Ok(Pass {
        id: row.get("id"),
        object: row.get("object_id"),
        scope: row.get("scope_ref"),
        level: row.code("level")?,
        until: row.get("until"),
        issue: row.get("issue_id"),
    })
}

/// Whether this actor may do this much with all of the object. Of several passes the one that goes furthest
/// and lasts longest counts. `NotFound` without any pass, as for something that does not exist, and
/// `Forbidden` when there is one that does not go this far: it is there, and they may ask for it.
pub async fn pass(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    object: PassObject,
    level: Level,
) -> Result<Pass, ErrorCode> {
    pass_in(tx, workspace, actor, object, None, level).await
}

/// The same for one part of the object. A pass for all of it counts here too, one for another part
/// does not.
pub async fn pass_in(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    object: PassObject,
    scope: Option<&str>,
    level: Level,
) -> Result<Pass, ErrorCode> {
    let row = sqlx::query(&format!(
        "SELECT *,scope_ref IS NULL OR scope_ref IS NOT DISTINCT FROM $5 AS here
         FROM ({HELD} AND p.object_id=$4) held
         ORDER BY here DESC,reach DESC,until DESC NULLS FIRST,id LIMIT 1"
    ))
    .bind(workspace)
    .bind(actor)
    .bind(wire(&object.kind))
    .bind(object.id)
    .bind(scope)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(NotFound)?;
    let pass = held(&row)?;
    (row.get("here") && pass.level >= level)
        .then_some(pass)
        .ok_or(Forbidden)
}

/// Everything of one kind that this actor may reach, each part with its furthest pass.
pub async fn passes(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    kind: PassKind,
) -> Result<Vec<Pass>, ErrorCode> {
    sqlx::query(&format!(
        "SELECT DISTINCT ON (object_id,scope_ref) * FROM ({HELD}) held
         ORDER BY object_id,scope_ref,reach DESC,until DESC NULLS FIRST,id"
    ))
    .bind(workspace)
    .bind(actor)
    .bind(wire(&kind))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?
    .iter()
    .map(held)
    .collect()
}

/// The open passes for these objects, the oldest first. For the pages of people.
pub async fn given(
    tx: &mut Tx<'_>,
    workspace: Id,
    kind: PassKind,
    objects: &[Id],
) -> Result<Vec<Given>, ErrorCode> {
    sqlx::query(
        "SELECT * FROM passes WHERE workspace_id=$1 AND object_kind=$2 AND object_id=ANY($3)
           AND ended_at IS NULL AND (until IS NULL OR until>clock_timestamp())
         ORDER BY created_at,id",
    )
    .bind(workspace)
    .bind(wire(&kind))
    .bind(objects)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?
    .iter()
    .map(|row| {
        let actor = || row.get::<Option<Id>, _>("to_actor").ok_or(Unavailable);
        Ok(Given {
            id: row.get("id"),
            object: PassObject {
                kind,
                id: row.get("object_id"),
            },
            scope: row.get("scope_ref"),
            to: match row.get("to_kind") {
                "everyone" => PassTo::Everyone,
                "role" => PassTo::Role(row.code("to_role")?),
                "person" => PassTo::Person(actor()?),
                "agent" => PassTo::Agent(actor()?),
                _ => return Err(Unavailable),
            },
            level: row.code("level")?,
            until: row.get("until"),
            issue: row.get("issue_id"),
            given_by: row.get("given_by"),
            given_at: row.get("created_at"),
        })
    })
    .collect()
}

/// A person opens an object for somebody. Whoever calls this has checked `Needs::Browser`: every
/// agent of a person can read the sign-in of their app. Ending needs only `Needs::Person`.
/// The same pass for the same receiver is replaced. This locks the workspace.
pub async fn give_pass(
    tx: &mut Tx<'_>,
    workspace: Id,
    giver: Id,
    give: Give<'_>,
) -> Result<Id, ErrorCode> {
    let (kind, role, actor) = match give.to {
        PassTo::Everyone => ("everyone", None, None),
        PassTo::Role(role) => ("role", Some(wire(&role)), None),
        PassTo::Person(id) => ("person", None, Some(id)),
        PassTo::Agent(id) => ("agent", None, Some(id)),
    };
    // Whoever is being removed takes everything of theirs along under the same lock, and an issue
    // ends under it.
    sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(workspace)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or(NotFound)?;
    let row = sqlx::query(
        "SELECT EXISTS(SELECT FROM actors WHERE workspace_id=$1 AND id=$2 AND kind='human'
             AND enabled AND archived_at IS NULL) AS giver,
           $3='everyone' OR $3='role' OR EXISTS(SELECT FROM actors a LEFT JOIN actors h
               ON h.workspace_id=a.workspace_id AND h.id=a.owner_id
             WHERE a.workspace_id=$1 AND a.id=$4 AND a.enabled AND a.archived_at IS NULL
               AND CASE $3 WHEN 'person' THEN a.kind='human'
                 ELSE a.kind='agent' AND h.enabled AND h.archived_at IS NULL END) AS receiver,
           $5::uuid IS NULL OR EXISTS(SELECT FROM issues WHERE workspace_id=$1 AND id=$5
             AND status NOT IN ('done','canceled') AND archived_at IS NULL) AS issue,
           $6::timestamptz IS NULL OR $6>clock_timestamp() AS time",
    )
    .bind(workspace)
    .bind(giver)
    .bind(kind)
    .bind(actor)
    .bind(give.issue)
    .bind(give.until)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    for (fine, code) in [
        ("giver", Forbidden),
        ("receiver", NotFound),
        ("issue", NotFound),
        ("time", InvalidInput),
    ] {
        if !row.get::<bool, _>(fine) {
            return Err(code);
        }
    }
    if let Some(parent) = give.parent {
        let row = sqlx::query(&format!("{HELD} AND p.object_id=$4 AND p.id=$5"))
            .bind(workspace)
            .bind(giver)
            .bind(wire(&give.object.kind))
            .bind(give.object.id)
            .bind(parent)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?
            .ok_or(NotFound)?;
        let own = held(&row)?;
        // The database keeps microseconds.
        let longer = own
            .until
            .is_some_and(|end| give.until.is_none_or(|until| until.trunc_subsecs(6) > end));
        let elsewhere = own.scope.is_some() && own.scope.as_deref() != give.scope;
        // Nobody gives on what they may only ask for.
        if own.level == Level::Ask || give.level > own.level || longer || elsewhere {
            return Err(Forbidden);
        }
    }
    sqlx::query(
        "UPDATE passes SET ended_at=clock_timestamp(),ended_by=$9
         WHERE workspace_id=$1 AND object_kind=$2 AND object_id=$3 AND to_kind=$4
           AND to_role IS NOT DISTINCT FROM $5 AND to_actor IS NOT DISTINCT FROM $6
           AND level=$7 AND issue_id IS NOT DISTINCT FROM $8
           AND scope_ref IS NOT DISTINCT FROM $10 AND ended_at IS NULL",
    )
    .bind(workspace)
    .bind(wire(&give.object.kind))
    .bind(give.object.id)
    .bind(kind)
    .bind(&role)
    .bind(actor)
    .bind(wire(&give.level))
    .bind(give.issue)
    .bind(giver)
    .bind(give.scope)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query_scalar(
        "INSERT INTO passes(workspace_id,object_kind,object_id,to_kind,to_role,to_actor,level,
             issue_id,given_by,scope_ref,until,parent_id,decision)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) RETURNING id",
    )
    .bind(workspace)
    .bind(wire(&give.object.kind))
    .bind(give.object.id)
    .bind(kind)
    .bind(role)
    .bind(actor)
    .bind(wire(&give.level))
    .bind(give.issue)
    .bind(giver)
    .bind(give.scope)
    .bind(give.until)
    .bind(give.parent)
    .bind(give.decision)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

/// A person ends a pass: the one who gave it, the one who has it, or an owner or admin. For anybody
/// else it is not there.
pub async fn end_pass(tx: &mut Tx<'_>, workspace: Id, person: Id, id: Id) -> Result<(), ErrorCode> {
    let ended = sqlx::query(
        "UPDATE passes p SET ended_at=clock_timestamp(),ended_by=$2 FROM actors me
         WHERE p.workspace_id=$1 AND p.id=$3 AND p.ended_at IS NULL
           AND me.workspace_id=$1 AND me.id=$2 AND me.kind='human' AND me.enabled AND me.archived_at IS NULL
           AND (p.given_by=me.id OR me.role IN ('owner','admin')
             OR me.id=(SELECT coalesce(a.owner_id,a.id) FROM actors a
                       WHERE a.workspace_id=p.workspace_id AND a.id=p.to_actor))",
    )
    .bind(workspace)
    .bind(person)
    .bind(id)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    (ended.rows_affected() == 1).then_some(()).ok_or(NotFound)
}

/// The object is gone, and every pass for it.
pub async fn end_passes(
    tx: &mut Tx<'_>,
    workspace: Id,
    object: PassObject,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE passes SET ended_at=clock_timestamp()
         WHERE workspace_id=$1 AND object_kind=$2 AND object_id=$3 AND ended_at IS NULL",
    )
    .bind(workspace)
    .bind(wire(&object.kind))
    .bind(object.id)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// These actors leave. What they were given ends, and what they gave.
pub async fn leave(tx: &mut Tx<'_>, workspace: Id, actors: &[Id]) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE passes SET ended_at=clock_timestamp() WHERE workspace_id=$1 AND ended_at IS NULL
           AND (to_actor=ANY($2) OR given_by=ANY($2))",
    )
    .bind(workspace)
    .bind(actors)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// Somebody goes through. `what` is the kind of use in one word, like `call` or `terminal`. Never
/// what was said, read or done.
pub async fn use_pass(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    pass: Id,
    what: &'static str,
) -> Result<Id, ErrorCode> {
    sqlx::query_scalar(
        "INSERT INTO pass_uses(workspace_id,pass_id,actor_id,what) VALUES($1,$2,$3,$4) RETURNING id",
    )
    .bind(workspace)
    .bind(pass)
    .bind(actor)
    .bind(what)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

/// They are back.
pub async fn used_pass(tx: &mut Tx<'_>, workspace: Id, id: Id) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE pass_uses SET ended_at=greatest(started_at,clock_timestamp())
         WHERE workspace_id=$1 AND id=$2 AND ended_at IS NULL",
    )
    .bind(workspace)
    .bind(id)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
