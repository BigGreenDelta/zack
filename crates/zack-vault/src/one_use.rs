use crate::{
    Tx, VaultRoot, connection,
    crypto::{self, Binding, Envelope},
    db, now, principal,
};
use chrono::{DateTime, Duration, Utc};
use sqlx::{PgPool, Row};
use zack_proto::{ErrorCode::*, *};

fn binding(workspace: Id, request: Id, id: Id, recipient: &str) -> Binding<'_> {
    Binding {
        workspace,
        collection: request,
        object: id,
        name: recipient,
        version: 1,
        r#use: None,
    }
}

pub async fn store_one_use(
    tx: &mut Tx<'_>,
    root: &VaultRoot,
    auth: AuthContext,
    request_id: Id,
    recipient_connection_id: Id,
    value: Secret,
    expires_at: DateTime<Utc>,
) -> Result<VersionedRef, ErrorCode> {
    if !auth.private {
        return Err(Forbidden);
    }
    principal(tx, auth).await?;
    let request = sqlx::query(
        "SELECT requester_id,requester_connection_id,claimed_by,claimant_connection_id,deadline
            FROM requests
        WHERE workspace_id=$1 AND id=$2 AND archived_at IS NULL AND state IN
            ('released','delivered') AND kind='handoff' FOR UPDATE",
    )
    .bind(auth.workspace)
    .bind(request_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(NotFound)?;
    if request.get::<Option<Id>, _>("requester_connection_id") != Some(recipient_connection_id)
        || request.get::<Option<Id>, _>("claimed_by") != Some(auth.actor)
        || request.get::<Option<Id>, _>("claimant_connection_id") != Some(auth.connection)
    {
        return Err(TargetMismatch);
    }
    connection(
        tx,
        auth.workspace,
        Target {
            actor: request.get("requester_id"),
            connection: recipient_connection_id,
        },
    )
    .await?;
    let time = now(tx).await?;
    let expiry = expires_at.min(time + Duration::hours(1)).min(
        request
            .get::<Option<Time>, _>("deadline")
            .unwrap_or(expires_at),
    );
    if expiry <= time {
        return Err(Expired);
    }
    let id = Id::new_v4();
    let env = crypto::seal(
        root,
        &binding(
            auth.workspace,
            request_id,
            id,
            &recipient_connection_id.to_string(),
        ),
        &value,
    )?;
    let result = sqlx::query(
        "INSERT INTO one_use_secrets(workspace_id,id,request_id,recipient_connection_id,
        key_epoch,salt,wrapping_nonce,wrapped_dek,data_nonce,ciphertext,expires_at)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) ON CONFLICT DO NOTHING",
    )
    .bind(auth.workspace)
    .bind(id)
    .bind(request_id)
    .bind(recipient_connection_id)
    .bind(env.epoch)
    .bind(env.salt)
    .bind(env.wrapping_nonce)
    .bind(env.wrapped_dek)
    .bind(env.data_nonce)
    .bind(env.ciphertext)
    .bind(expiry)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if result.rows_affected() != 1 {
        return Err(Consumed);
    }
    Ok(VersionedRef {
        r#ref: Ref::Object {
            kind: "one_use".into(),
            id,
        },
        rev: Rev::from(1),
    })
}

/// Erase expired envelopes even when the receive transaction was rolled back.
/// This owns a separate transaction and applies the workspace scope for RLS.
pub async fn purge_expired_one_use(pool: &PgPool, workspace: Id) -> Result<u64, ErrorCode> {
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query("SELECT set_config('zack.workspace_id',$1,true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let count = purge_expired(&mut tx, workspace, None).await?;
    tx.commit().await.map_err(db)?;
    Ok(count)
}

pub(crate) async fn purge_expired(
    tx: &mut Tx<'_>,
    workspace: Id,
    id: Option<Id>,
) -> Result<u64, ErrorCode> {
    let result = sqlx::query(
        "UPDATE one_use_secrets SET consumed_at=clock_timestamp(),updated_at=clock_timestamp(),
            rev=rev+1,wrapped_dek=NULL,ciphertext=NULL
         WHERE workspace_id=$1 AND ($2::uuid IS NULL OR id=$2)
           AND wrapped_dek IS NOT NULL AND expires_at<=statement_timestamp()",
    )
    .bind(workspace)
    .bind(id)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(result.rows_affected())
}

pub async fn receive(
    tx: &mut Tx<'_>,
    root: &VaultRoot,
    auth: AuthContext,
    input: KeyReceiveInput,
) -> Result<KeyReceiveOutput, ErrorCode> {
    if !auth.private {
        return Err(Forbidden);
    }
    principal(tx, auth).await?;
    let row = sqlx::query(
        "SELECT s.*,r.state AS request_state FROM one_use_secrets s
        JOIN requests r ON r.workspace_id=s.workspace_id AND r.id=s.request_id
        WHERE s.workspace_id=$1 AND s.id=$2 AND s.archived_at IS NULL AND r.archived_at IS
            NULL FOR UPDATE OF r,s",
    )
    .bind(auth.workspace)
    .bind(input.id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(NotFound)?;
    if row.get::<Id, _>("recipient_connection_id") != auth.connection {
        return Err(TargetMismatch);
    }
    if row.get::<Option<Time>, _>("consumed_at").is_some() {
        return Err(Consumed);
    }
    if row.get::<Option<Time>, _>("revoked_at").is_some() {
        return Err(Forbidden);
    }
    if row.get::<Time, _>("expires_at") <= now(tx).await? {
        purge_expired(tx, auth.workspace, Some(input.id)).await?;
        return Err(Expired);
    }
    if !matches!(
        row.get::<&str, _>("request_state"),
        "released" | "delivered"
    ) {
        return Err(Forbidden);
    }
    if row.get::<i64, _>("rev") != input.expected.get() {
        return Err(StaleRevision);
    }
    let secret = crypto::unseal(
        root,
        &binding(
            auth.workspace,
            row.get("request_id"),
            input.id,
            &auth.connection.to_string(),
        ),
        &Envelope::read(&row)?,
    )?;
    // Erase even if the deadline passed during decryption. Only return a
    // secret consumed strictly before its deadline.
    let timely: bool = sqlx::query_scalar(
        "UPDATE one_use_secrets SET
            consumed_at=clock_timestamp(),updated_at=clock_timestamp(),rev=rev+1,
        wrapped_dek=NULL,ciphertext=NULL WHERE workspace_id=$1 AND id=$2 AND consumed_at IS
            NULL RETURNING consumed_at<expires_at",
    )
    .bind(auth.workspace)
    .bind(input.id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if !timely {
        return Err(Expired);
    }
    Ok(secret)
}
