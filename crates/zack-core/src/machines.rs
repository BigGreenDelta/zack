//! The computers of a person that reach each other. See docs/ROAD.md.
//!
//! The server can only take away. It passes on who signed what, and every computer checks that and
//! decides itself who comes in.
use crate::access::{Why, because, db};
use crate::{Tx, auth::signed_in_sql};
use chrono::Utc;
use sqlx::{Row, postgres::PgRow};
use std::collections::HashMap;
use zack_proto::{
    ErrorCode, Id, Time,
    road::{Computer, Computers, Key, LINE_MINUTES, Signed, Stop},
    screen::{Did, Screen},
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
            screen: screen(row),
        })
    });
    Ok(Computers {
        person,
        relay,
        me,
        computers: computers.collect::<Result<_, ErrorCode>>()?,
    })
}

/// What the computer said, and whether somebody told it to stop since. One that a newer version wrote and that
/// nobody can read here is off.
fn screen(row: &PgRow) -> Screen {
    let said: Option<sqlx::types::Json<serde_json::Value>> = row.get("screen");
    let said = said.and_then(|said| serde_json::from_value(said.0).ok());
    let mut screen: Screen = said.unwrap_or_default();
    // One whose time is over is over, also when its computer never came back to say so.
    screen.turn = screen.turn.filter(|turn| turn.until > Utc::now());
    let stop: Option<Id> = row.get("screen_stop");
    if let Some(turn) = &mut screen.turn {
        turn.stopping = stop == Some(turn.id);
        // For `refuse_driven` alone.
        (turn.since, turn.stop_at) = (None, None);
    }
    screen
}
/// What agents wanted and did at the screens of the computers of this person, with the name of each, newest first.
pub async fn screen_log(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
) -> Result<Vec<(String, Did)>, ErrorCode> {
    let rows: Vec<(String, sqlx::types::Json<serde_json::Value>)> = sqlx::query_as(
        "SELECT name,screen_log FROM machines
         WHERE workspace_id=$1 AND person_id=$2 AND name IS NOT NULL AND screen_log IS NOT NULL",
    )
    .bind(workspace)
    .bind(person)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut all = vec![];
    for (name, log) in rows {
        let log: Vec<Did> = serde_json::from_value(log.0).unwrap_or_default();
        all.extend(log.into_iter().map(|did| (name.clone(), did)));
    }
    all.sort_by_key(|(_, did)| std::cmp::Reverse(did.at));
    Ok(all)
}
/// Where a yes comes from, as far as anybody knows.
#[derive(Clone, Copy, Debug)]
pub enum Place<'a> {
    /// The computer of this sign-in.
    Connection(Id),
    /// The browser of this sign-in on this system, by both what it says now and what it said when its person signed in.
    /// `None`: on any.
    Browser(Id, Option<&'a str>),
    Unknown,
}
/// Refuses a yes of `person` that may come from a computer whose screen an agent uses now. Whose hand it was cannot be
/// told there. Whatever is not known counts as that computer, and so does a sign-in that is younger than the turn of the
/// agent: whoever has that screen can sign in and call it a phone.
pub async fn refuse_driven(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    from: Place<'_>,
) -> Result<(), ErrorCode> {
    let (connection, system) = match from {
        Place::Connection(id) => (Some(id), None),
        Place::Browser(id, system) => (Some(id), system),
        Place::Unknown => (None, None),
    };
    let driven: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM machines m
           JOIN connections there ON there.workspace_id=m.workspace_id AND there.id=m.connection_id
           LEFT JOIN connections here ON here.workspace_id=m.workspace_id AND here.id=$3
         WHERE m.workspace_id=$1 AND m.person_id=$2 AND m.removed_at IS NULL
           AND m.screen->'turn'->>'state'='acts' AND (m.screen->'turn'->>'until')::timestamptz>now()
           AND (($4::text IS NULL OR m.system=$4) AND (here.host IS NULL OR there.host IS NULL OR here.host=there.host)
             -- A turn from before the server wrote down its start began at most so long ago.
             OR here.created_at>=coalesce((m.screen->'turn'->>'since')::timestamptz,
                  (m.screen->'turn'->>'until')::timestamptz-interval '8 hours 5 minutes')
               -- Told to stop, and it did not answer in the time in which it ends by itself without the server.
               AND NOT coalesce(m.screen_stop::text=m.screen->'turn'->>'id'
                 AND (m.screen->'turn'->>'stop_at')::timestamptz<now()-interval '2 minutes',false)))",
    )
    .bind(workspace)
    .bind(person)
    .bind(connection)
    .bind(system)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if driven {
        because(Why::Driven);
        return Err(ErrorCode::Forbidden);
    }
    Ok(())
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
