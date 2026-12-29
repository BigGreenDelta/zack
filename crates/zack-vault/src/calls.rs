//! Requests that Zack sends with a key. The key goes to the sender and nowhere else.
use crate::{Tx, VaultRoot, db, leases, now, principal, store};
use sqlx::{Row, postgres::PgRow};
use std::time::Duration;
use zack_proto::{ErrorCode::*, *};

/// One request before it is sent. Everything here comes from the caller.
pub struct Wanted<'a> {
    pub key: &'a KeyName,
    /// The host of a full address. It has to be the one of the key.
    pub host: Option<&'a str>,
    pub method: &'a str,
    /// Names of the headers the caller sets, in lower case.
    pub headers: &'a [String],
    pub idempotency_key: &'a str,
}
/// Permission for exactly one request. The record of it is written.
pub struct Started {
    pub id: Id,
    pub value: Secret,
    pub used: KeyUse,
    /// What is left of the release.
    pub left: Duration,
}
#[derive(Debug, PartialEq)]
pub enum Refusal {
    Code(ErrorCode),
    /// This key has no host, so only a program can use it.
    NoHost,
    /// Nobody released the current version to this connection.
    NotReleased,
    /// The key belongs to this other host.
    OtherHost(Host),
    /// The caller set the header that carries the key.
    OwnHeader(String),
    /// Sent before with the same idempotency key, with the answer if there was one.
    Repeated(Option<u16>),
}
impl From<ErrorCode> for Refusal {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}

fn status(row: &PgRow, column: &str) -> Result<Option<u16>, ErrorCode> {
    row.try_get::<Option<i16>, _>(column)
        .map_err(db)?
        .map(|n| u16::try_from(n).map_err(|_| Unavailable))
        .transpose()
}
pub(crate) fn summary(row: &PgRow) -> Result<Option<KeyCalls>, ErrorCode> {
    let count: i64 = row.try_get("calls").map_err(db)?;
    let last_at: Option<Time> = row.try_get("last_at").map_err(db)?;
    Ok(match last_at {
        Some(last_at) => Some(KeyCalls {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            last_at,
            last_status: status(row, "last_status")?,
        }),
        None => None,
    })
}

async fn earlier(
    tx: &mut Tx<'_>,
    auth: AuthContext,
    key: &str,
) -> Result<Option<Refusal>, ErrorCode> {
    sqlx::query(
        "SELECT status FROM key_calls
        WHERE workspace_id=$1 AND connection_id=$2 AND idempotency_key=$3",
    )
    .bind(auth.workspace)
    .bind(auth.connection)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .map(|row| Ok(Refusal::Repeated(status(&row, "status")?)))
    .transpose()
}

/// Checks the release like `key.redeem` does and writes the record. The caller sends the
/// request only after this transaction is committed, so no request goes out unrecorded
/// and none goes out twice.
pub async fn begin(
    tx: &mut Tx<'_>,
    root: &VaultRoot,
    auth: AuthContext,
    wanted: Wanted<'_>,
) -> Result<Started, Refusal> {
    let key = wanted.idempotency_key;
    let actor = principal(tx, auth).await?;
    if let Some(refusal) = earlier(tx, auth, key).await? {
        return Err(refusal);
    }
    let (slug, name) = wanted.key.parts();
    let found: Option<(Id, i64)> = sqlx::query_as(
        "SELECT l.id,s.current_version FROM key_collections c
        JOIN secrets s ON s.workspace_id=c.workspace_id AND s.collection_id=c.id
          AND s.name=$3 AND s.archived_at IS NULL
        JOIN key_leases l ON l.workspace_id=c.workspace_id AND l.target_actor_id=$4
          AND l.target_connection_id=$5 AND l.state='active' AND l.revoked_at IS NULL
          AND l.archived_at IS NULL AND l.refs @> jsonb_build_array(
            jsonb_build_object('ref',c.slug||'/'||s.name,'version',s.current_version::text))
        JOIN key_leases r ON r.workspace_id=l.workspace_id AND r.id=l.root_id
          AND r.state='active' AND r.revoked_at IS NULL
        JOIN connections p ON p.workspace_id=r.workspace_id AND p.id=r.target_connection_id
          AND p.archived_at IS NULL AND p.revoked_at IS NULL
        JOIN actors a ON a.workspace_id=p.workspace_id AND a.id=r.target_actor_id
          AND a.enabled AND a.archived_at IS NULL
        JOIN actors o ON o.workspace_id=a.workspace_id AND o.id=coalesce(a.owner_id,a.id)
          AND o.enabled AND o.archived_at IS NULL
        WHERE c.workspace_id=$1 AND c.slug=$2 AND c.archived_at IS NULL
          AND least(l.expires_at,r.expires_at)>clock_timestamp()
        ORDER BY least(l.expires_at,r.expires_at) DESC,l.id LIMIT 1",
    )
    .bind(auth.workspace)
    .bind(slug)
    .bind(name)
    .bind(auth.actor)
    .bind(auth.connection)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some((id, version)) = found else {
        let input = KeyGetInput {
            r#ref: wanted.key.clone(),
        };
        let meta = store::get(tx, root, auth, input).await?;
        return Err(match meta.r#use {
            Some(_) => Refusal::NotReleased,
            None => Refusal::NoHost,
        });
    };
    let (held, keys) = leases::lock_leases(tx, auth.workspace, &[id]).await?;
    let (lease, until) = leases::usable(tx, auth, actor.human, id, &held, &keys).await?;
    let key_ref = KeyRef {
        r#ref: wanted.key.clone(),
        version: Rev::new(version)?,
    };
    let policy = keys
        .get(wanted.key)
        .filter(|_| lease.refs.contains(&key_ref))
        .ok_or(KeyChanged)?;
    let (value, used) = leases::open(tx, root, auth.workspace, &key_ref, policy).await?;
    let used = used.ok_or(Refusal::NoHost)?;
    if wanted.host.is_some_and(|h| h != used.host.as_str()) {
        return Err(Refusal::OtherHost(used.host));
    }
    if let Place::Header(own) = &used.place
        && wanted.headers.contains(own)
    {
        return Err(Refusal::OwnHeader(own.clone()));
    }
    let id: Option<Id> = sqlx::query_scalar(
        "INSERT INTO key_calls(workspace_id,actor_id,connection_id,lease_id,key_ref,key_version,
            host,method,idempotency_key)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)
        ON CONFLICT (workspace_id,connection_id,idempotency_key) DO NOTHING RETURNING id",
    )
    .bind(auth.workspace)
    .bind(auth.actor)
    .bind(auth.connection)
    .bind(lease.id)
    .bind(wanted.key.as_str())
    .bind(version)
    .bind(used.host.as_str())
    .bind(wanted.method)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(id) = id else {
        let refusal = earlier(tx, auth, key).await?;
        return Err(refusal.unwrap_or(Refusal::Repeated(None)));
    };
    let stamp = now(tx).await?;
    let left = (until - stamp).to_std().map_err(|_| Expired)?;
    sqlx::query("UPDATE key_leases SET used_at=$3,updated_at=$3 WHERE workspace_id=$1 AND id=$2")
        .bind(auth.workspace)
        .bind(lease.id)
        .bind(stamp)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(Started {
        id,
        value,
        used,
        left,
    })
}

/// Whether nobody took back the key of this call. Its time may be over: the answer came before that.
pub async fn stands(
    tx: &mut Tx<'_>,
    workspace: Id,
    connection: Id,
    key: &str,
) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM key_calls k
           JOIN key_leases l ON l.workspace_id=k.workspace_id AND l.id=k.lease_id AND l.revoked_at IS NULL
           JOIN key_leases r ON r.workspace_id=l.workspace_id AND r.id=l.root_id AND r.revoked_at IS NULL
         WHERE k.workspace_id=$1 AND k.connection_id=$2 AND k.idempotency_key=$3)",
    )
    .bind(workspace)
    .bind(connection)
    .bind(key)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

/// The status of the service, once its answer begins.
pub async fn answered(
    tx: &mut Tx<'_>,
    workspace: Id,
    id: Id,
    status: u16,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE key_calls SET status=$3,answered_at=clock_timestamp()
        WHERE workspace_id=$1 AND id=$2 AND status IS NULL",
    )
    .bind(workspace)
    .bind(id)
    .bind(i16::try_from(status).map_err(|_| Unavailable)?)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
