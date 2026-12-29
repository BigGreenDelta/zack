//! The computers of a person that reach each other. See docs/ROAD.md.
//!
//! The server can only take away. It passes on who signed what, and every computer checks that and
//! decides itself who comes in.
use crate::access::db;
use crate::{Tx, auth::signed_in_sql};
use sqlx::{Row, postgres::PgRow};
use std::collections::HashMap;
use zack_proto::{
    ErrorCode, Id, Time,
    road::{Computer, Computers, Key, LINE_MINUTES, Signed, Stop},
};

fn key(row: &PgRow, column: &str) -> Result<Key, ErrorCode> {
    let bytes: &[u8] = row.get(column);
    Ok(Key(bytes.try_into().map_err(|_| ErrorCode::Unavailable)?))
}

/// The computers of a person, for the one that is signed in with `connection` or for the person.
///
/// It also names those that were removed. The signature of one that is still there may lead through them.
pub async fn list(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    connection: Option<Id>,
    relay: String,
    online: impl Fn(&Key) -> bool,
) -> Result<Computers, ErrorCode> {
    let rows = sqlx::query(&format!(
        "SELECT m.*,coalesce((extract(epoch FROM m.asked_at)*1000000)::bigint,0) AS asked,
            coalesce((extract(epoch FROM m.agents_asked_at)*1000000)::bigint,0) AS agents_asked,
            m.removed_at IS NULL AND EXISTS(SELECT FROM connections c
              WHERE c.workspace_id=m.workspace_id AND c.id=m.connection_id AND {}) AS live
         FROM machines m WHERE m.workspace_id=$1 AND m.person_id=$2 AND m.name IS NOT NULL
         ORDER BY m.name,m.created_at LIMIT 1000",
        signed_in_sql("c")
    ))
    .bind(workspace)
    .bind(person)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mine = |row: &&PgRow| row.get("live") && Some(row.get("connection_id")) == connection;
    let me = rows.iter().find(mine).map(|row| row.get("id"));
    let computers = rows.iter().map(|row| {
        let (key, live) = (key(row, "key")?, row.get("live"));
        let asked: i64 = row.get("asked");
        let looked: Option<Time> = row.get("looked_at");
        Ok(Computer {
            id: row.get("id"),
            name: row.get("name"),
            system: row.get("system"),
            root: row.get("root"),
            closed: row.get("closed"),
            online: live && online(&key),
            removed: !live,
            stop: match (asked, looked) {
                (0, _) => Stop::No,
                (_, None) => Stop::Asked,
                (_, Some(_)) => Stop::Done,
            },
            asked,
            agents_allowed: row.get("agents_allowed"),
            agents_asked: row.get("agents_asked"),
            signed: Signed {
                by: self::key(row, "signed_by")?,
                at: row.get("signed_ms"),
                reaches: row.get("reaches"),
                signature: hex::encode(row.get::<&[u8], _>("signature")),
            },
            key,
        })
    });
    Ok(Computers {
        person,
        relay,
        me,
        computers: computers.collect::<Result<_, ErrorCode>>()?,
    })
}

/// Who may meet at the relay, and in which room. One that is being added is there already, because
/// the computer that signs for it is only reached this way. All others still refuse it.
pub async fn rooms(
    tx: &mut Tx<'_>,
    workspace: Id,
    keys: &[Key],
) -> Result<HashMap<Key, Id>, ErrorCode> {
    let keys: Vec<&[u8]> = keys.iter().map(|key| &key.0[..]).collect();
    let rows = sqlx::query(&format!(
        "SELECT m.key,m.person_id FROM machines m JOIN connections c
           ON c.workspace_id=m.workspace_id AND c.id=m.connection_id
         WHERE m.workspace_id=$1 AND m.key=ANY($2) AND m.removed_at IS NULL AND {}
           AND (m.name IS NOT NULL OR m.created_at>now()-make_interval(mins=>$3))",
        signed_in_sql("c")
    ))
    .bind(workspace)
    .bind(keys)
    .bind(LINE_MINUTES as i32)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let room = |row: &PgRow| Ok((key(row, "key")?, row.get("person_id")));
    rows.iter().map(room).collect()
}
/// A removed computer proved its key at the relay and was sent away, so it knows.
pub async fn looked(tx: &mut Tx<'_>, workspace: Id, it: &Key) -> Result<bool, ErrorCode> {
    let done = sqlx::query(
        "UPDATE machines SET looked_at=clock_timestamp()
         WHERE workspace_id=$1 AND key=$2 AND removed_at IS NOT NULL AND looked_at IS NULL",
    )
    .bind(workspace)
    .bind(&it.0[..])
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(done.rows_affected() > 0)
}
