use crate::{Tx, VaultRoot, db, principal};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use ed25519_dalek::VerifyingKey;
use ring::digest::{SHA256, digest};
use sqlx::Row;
use zack_proto::{ErrorCode::*, *};

fn parse(input: &str) -> Result<(String, String), ErrorCode> {
    const PREFIX: &[u8] = b"\x00\x00\x00\x0bssh-ed25519\x00\x00\x00\x20";
    if input.trim().contains(['\n', '\r', '\0']) {
        return Err(InvalidInput);
    }
    let mut fields = input.split_ascii_whitespace();
    if fields.next() != Some("ssh-ed25519") {
        return Err(InvalidInput);
    }
    let wire = STANDARD
        .decode(fields.next().ok_or(InvalidInput)?)
        .map_err(|_| InvalidInput)?;
    let bytes = wire
        .strip_prefix(PREFIX)
        .ok_or(InvalidInput)?
        .try_into()
        .map_err(|_| InvalidInput)?;
    let key = VerifyingKey::from_bytes(bytes).map_err(|_| InvalidInput)?;
    if key.is_weak() {
        return Err(InvalidInput);
    }
    let fingerprint = format!("SHA256:{}", STANDARD_NO_PAD.encode(digest(&SHA256, &wire)));
    Ok((
        format!("ssh-ed25519 {}", STANDARD.encode(wire)),
        fingerprint,
    ))
}

pub async fn ssh(
    tx: &mut Tx<'_>,
    _root: &VaultRoot,
    auth: AuthContext,
    input: KeySshInput,
) -> Result<KeySshOutput, ErrorCode> {
    let actor = principal(tx, auth).await?;
    let admin = actor.human && actor.admin && input.actor != auth.actor;
    if input.actor != auth.actor && !admin || input.verified && !admin {
        return Err(Forbidden);
    }
    let (public_key, fingerprint) = parse(&input.public_key)?;
    let old = sqlx::query(
        "SELECT rev,public_key,verified_by,verified_at FROM actor_public_keys
        WHERE workspace_id=$1 AND id=$2 AND actor_id=$3 AND archived_at IS NULL FOR UPDATE",
    )
    .bind(auth.workspace)
    .bind(input.id)
    .bind(input.actor)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let rev = old.as_ref().map_or(0, |r| r.get("rev"));
    if input.expected.get() != rev {
        return Err(StaleRevision);
    }
    let same = old
        .as_ref()
        .is_some_and(|row| row.get::<&str, _>("public_key") == public_key);
    if input.verified && !same {
        return Err(InvalidTransition);
    }
    // Keep provenance in the append-only audit log. A repeated upload of
    // the same fingerprint must never let a previous uploader verify it.
    let subject = Ref::Object {
        kind: "public_key".into(),
        id: input.id,
    };
    let (verified_by, verified_at) = if input.verified {
        let independent: Option<bool> = sqlx::query_scalar(
            "SELECT bool_and(actor_id<>$3) FROM audit_events
             WHERE workspace_id=$1 AND subjects @> ARRAY[$2::text] AND op='key.ssh.upload'
               AND safe_changes->0->>'after'=$4",
        )
        .bind(auth.workspace)
        .bind(subject.to_string())
        .bind(auth.actor)
        .bind(&fingerprint)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        // Legacy keys without a known uploader need a fresh registration.
        if independent != Some(true) {
            return Err(Forbidden);
        }
        (Some(auth.actor), Some(crate::now(tx).await?))
    } else {
        (None, None)
    };
    let row = sqlx::query(
        "INSERT INTO
            actor_public_keys(workspace_id,id,actor_id,public_key,fingerprint,verified_by,verified_at)
        VALUES($1,$2,$3,$4,$5,$6,$7)
        ON CONFLICT(workspace_id,id) DO UPDATE SET
            public_key=$4,fingerprint=$5,verified_by=$6,verified_at=$7,
        rev=actor_public_keys.rev+1,updated_at=clock_timestamp()
        WHERE actor_public_keys.rev=$8 AND actor_public_keys.actor_id=$3 RETURNING rev",
    )
        .bind(auth.workspace).bind(input.id).bind(input.actor).bind(&public_key).bind(&fingerprint)
        .bind(verified_by).bind(verified_at).bind(rev).fetch_optional(&mut **tx).await.map_err(|e|{
            if e.as_database_error().is_some_and(|e|e.is_unique_violation()){InvalidInput}else{db(e)}
        })?.ok_or(StaleRevision)?;
    if !input.verified {
        let change = Change {
            subject: subject.clone(),
            field: "fingerprint".into(),
            before: None,
            after: Some(serde_json::Value::String(fingerprint.clone())),
        };
        sqlx::query(
            "INSERT INTO audit_events(workspace_id,actor_id,connection_id,sync_seq,op,subjects,safe_changes)
             VALUES ($1,$2,$3,(SELECT sync_seq FROM workspaces WHERE id=$1),
                     'key.ssh.upload',ARRAY[$4::text],$5)",
        )
        .bind(auth.workspace)
        .bind(auth.actor)
        .bind(auth.connection)
        .bind(subject.to_string())
        .bind(sqlx::types::Json([change]))
        .execute(&mut **tx).await.map_err(db)?;
    }
    Ok(PublicKey {
        id: input.id,
        rev: Rev::new(row.get("rev"))?,
        actor: input.actor,
        public_key,
        fingerprint,
        verified: input.verified,
    })
}
