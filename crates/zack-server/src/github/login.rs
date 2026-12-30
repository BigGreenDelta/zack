//! Personal GitHub sign-in. The repository installation never speaks for a person.
use super::{HTTP, web};
use crate::{
    App,
    auth::{self, Caller},
    db,
    hub::account::{binding, opened, root, sealed, whole},
    keys::{b64, random, sha256},
    oauth,
};
use axum::http::{HeaderValue, request::Parts};
use reqwest::Url;
use serde::{Deserialize, de::DeserializeOwned};
use sqlx::Row;
use zack_core::{
    Tx,
    auth::{signed_in_sql, welcome_sql},
};
use zack_proto::{
    ErrorCode::{self, *},
    Id,
};
use zack_vault::VaultRoot;
use zeroize::{Zeroize, Zeroizing};

pub(crate) const CALLBACK: &str = "/login/github/callback";
const ACCOUNT: &str = "github sign-in";

pub(crate) fn configured(app: &App) -> bool {
    app.config.github_client_id.is_some()
        && app.config.github_client_secret.is_some()
        && app.core.root.is_some()
}

#[derive(Deserialize)]
struct Account {
    id: i64,
    login: String,
}

#[derive(Deserialize)]
struct Membership {
    state: String,
    organization: Account,
}

#[derive(Deserialize)]
struct Address {
    email: String,
    verified: bool,
    primary: bool,
}

// Only an unambiguous refusal may close a person's connections. In particular
// GitHub also uses 403 when a rate limit has been reached.
async fn get<T: DeserializeOwned>(
    app: &App,
    path: &str,
    token: Option<&str>,
) -> Result<T, ErrorCode> {
    let base = app
        .config
        .github_api_url
        .as_deref()
        .unwrap_or("https://api.github.com");
    let mut request = HTTP
        .get(format!("{base}{path}"))
        .header("accept", "application/vnd.github+json");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.map_err(|_| Unavailable)?;
    let status = response.status().as_u16();
    let headers = response.headers();
    if status == 403
        && (headers.contains_key("retry-after")
            || headers
                .get("x-ratelimit-remaining")
                .is_some_and(|v| v == "0"))
    {
        return Err(Unavailable);
    }
    // A token with reduced scopes can hide a private membership even in a
    // successful response. Treat this like a failed renewal, not a departure.
    let membership = path.starts_with("/user/memberships/orgs");
    if membership
        && matches!(status, 200 | 403 | 404)
        && let Some(scopes) = headers.get("x-oauth-scopes").and_then(|v| v.to_str().ok())
        && !scopes
            .split(',')
            .any(|s| matches!(s.trim(), "read:org" | "write:org" | "admin:org"))
    {
        return Err(Unauthenticated);
    }
    match status {
        200 => serde_json::from_slice(&whole(response).await.map_err(|_| Unavailable)?)
            .map_err(|_| Unavailable),
        404 if path.starts_with("/user/memberships/orgs/") => Err(NotFound),
        404 if membership => Err(Unavailable),
        401 | 404 => Err(Forbidden),
        403 if membership => {
            let body = whole(response).await.map_err(|_| Unavailable)?;
            let reason = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let message = reason["message"].as_str().unwrap_or_default();
            if message.to_ascii_lowercase().contains("rate limit") {
                Err(Unavailable)
            } else if message.contains("OAuth App access restrictions") {
                Err(Forbidden)
            } else {
                Err(Unauthenticated)
            }
        }
        _ => Err(Unavailable),
    }
}

struct Organization {
    id: i64,
    login: String,
    revision: Id,
}

async fn organization(tx: &mut Tx<'_>, ws: Id) -> Result<Option<Organization>, ErrorCode> {
    let row = sqlx::query("SELECT * FROM github_organizations WHERE workspace_id=$1")
        .bind(ws)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    Ok(row.map(|r| Organization {
        id: r.get("organization_id"),
        login: r.get("login"),
        revision: r.get("revision"),
    }))
}

pub(crate) async fn enabled(app: &App) -> Result<bool, ErrorCode> {
    if !configured(app) {
        return Ok(false);
    }
    let Some(ws) = app.home().await? else {
        return Ok(false);
    };
    Ok(organization(&mut app.scoped(ws, Id::nil()).await?, ws)
        .await?
        .is_some())
}

async fn membership(app: &App, ws: Id, org: &Organization, token: &str) -> Result<(), ErrorCode> {
    let path = format!("/user/memberships/orgs/{}", org.login);
    match get::<Membership>(app, &path, Some(token)).await {
        Ok(member) if member.organization.id == org.id => {
            return match member.state.as_str() {
                "active" => Ok(()),
                "pending" => Err(Forbidden),
                _ => Err(Unavailable),
            };
        }
        // GitHub returns 404 for an old name. Somebody else may even have taken it.
        Err(NotFound) | Ok(_) => {}
        Err(error) => return Err(error),
    }
    let mut page = 1;
    loop {
        let path = format!("/user/memberships/orgs?state=active&per_page=100&page={page}");
        let memberships: Vec<Membership> = get(app, &path, Some(token)).await?;
        if let Some(found) = memberships.iter().find(|m| m.organization.id == org.id) {
            if found.state != "active" {
                return Err(Forbidden);
            }
            let name = &found.organization.login;
            if !valid_name(name) {
                return Err(Unavailable);
            }
            let mut tx = app.scoped(ws, Id::nil()).await?;
            sqlx::query(
                "UPDATE github_organizations SET login=$4
                 WHERE workspace_id=$1 AND revision=$2 AND login=$3",
            )
            .bind(ws)
            .bind(org.revision)
            .bind(&org.login)
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            return tx.commit().await.map_err(db);
        }
        if memberships.len() < 100 {
            return Err(Forbidden);
        }
        page += 1;
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 39
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

/// Repeat the session and role checks under the same lock as a removal.
async fn locked(app: &App, caller: &Caller, owner: bool) -> Result<Tx<'static>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    oauth::lock_workspace(&mut tx, p.workspace).await?;
    let role: Option<String> = sqlx::query_scalar(&format!(
        "SELECT a.role FROM actors a JOIN connections c
        ON c.workspace_id=a.workspace_id AND c.actor_id=a.id
        WHERE a.workspace_id=$1 AND a.id=$2 AND c.id=$3 AND a.kind='human' AND {}",
        signed_in_sql("c")
    ))
    .bind(p.workspace)
    .bind(p.actor)
    .bind(p.connection)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    if role.is_none()
        || owner && role.as_deref() != Some("owner")
        || caller.via != auth::Via::Cookie
    {
        return Err(Forbidden);
    }
    Ok(tx)
}

async fn commit(
    app: &App,
    mut tx: Tx<'_>,
    caller: &Caller,
    op: &str,
    subject: Id,
) -> Result<(), ErrorCode> {
    let p = caller.principal;
    let hint = oauth::record(
        &mut tx,
        p.workspace,
        p.actor,
        Some(p.connection),
        op,
        &[("actor", subject)],
    )
    .await?;
    tx.commit().await.map_err(db)?;
    app.core.publish_hint(hint);
    Ok(())
}

pub(crate) async fn set(app: &App, caller: &Caller, name: &str) -> Result<(), ErrorCode> {
    let p = caller.principal;
    drop(locked(app, caller, true).await?);
    let name = name.trim();
    let next = if name.is_empty() {
        None
    } else {
        if !configured(app) || !valid_name(name) {
            return Err(InvalidInput);
        }
        let account: Account = get(app, &format!("/orgs/{name}"), None)
            .await
            .map_err(|e| if e == Forbidden { InvalidInput } else { e })?;
        if !account.login.eq_ignore_ascii_case(name) || account.id <= 0 {
            return Err(InvalidInput);
        }
        Some(account)
    };
    let mut tx = locked(app, caller, true).await?;
    let prior = organization(&mut tx, p.workspace).await?;
    if prior.as_ref().map(|org| org.id) != next.as_ref().map(|org| org.id) {
        // Saving the displayed name must not switch to a new owner of that name.
        if prior
            .as_ref()
            .is_some_and(|org| org.login.eq_ignore_ascii_case(name))
        {
            return Err(InvalidInput);
        }
        sqlx::query(
            "UPDATE github_sign_ins SET epoch=NULL,envelope=NULL,status='disconnected'
            WHERE workspace_id=$1 AND status<>'removed' AND NOT (created_actor AND status='refused' AND actor_id<>$2)",
        )
        .bind(p.workspace)
        .bind(p.actor)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    }
    sqlx::query("DELETE FROM github_organizations WHERE workspace_id=$1")
        .bind(p.workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    if let Some(org) = next {
        sqlx::query(
            "INSERT INTO github_organizations(workspace_id,organization_id,login) VALUES($1,$2,$3)",
        )
        .bind(p.workspace)
        .bind(org.id)
        .bind(org.login)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    }
    commit(app, tx, caller, "github.organization", p.actor).await
}

pub(crate) async fn disconnect(
    app: &App,
    caller: &Caller,
    link: Option<Id>,
) -> Result<(), ErrorCode> {
    let mut tx = locked(app, caller, link.is_some()).await?;
    let p = caller.principal;
    // Owner forms name the exact link they saw, never a later replacement.
    let actor = sqlx::query_scalar(
        "UPDATE github_sign_ins SET status='disconnected',epoch=NULL,envelope=NULL
        WHERE workspace_id=$1 AND status IN ('active','unavailable','refused')
        AND ($3::uuid IS NULL AND actor_id=$2 OR id=$3)
        AND (actor_id<>$2 OR (NOT created_actor AND EXISTS(
            SELECT FROM actors WHERE workspace_id=$1 AND id=$2 AND verified_email IS NOT NULL)))
        RETURNING actor_id",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(link)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(Forbidden)?;
    commit(app, tx, caller, "github.unlink", actor).await
}

/// Release the GitHub ID only. The removed actor stays disabled for good.
pub(crate) async fn release(app: &App, caller: &Caller, link: Id) -> Result<(), ErrorCode> {
    let mut tx = locked(app, caller, true).await?;
    let actor = sqlx::query_scalar(
        "DELETE FROM github_sign_ins WHERE workspace_id=$1 AND id=$2 AND status='removed'
         RETURNING actor_id",
    )
    .bind(caller.principal.workspace)
    .bind(link)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(Forbidden)?;
    commit(app, tx, caller, "github.unlink", actor).await
}

// Neither a verifier nor a return address comes from the callback.
fn proof(app: &App, state: &str, browser: &str) -> (Vec<u8>, String) {
    let parts = [state.as_bytes(), browser.as_bytes()];
    (
        app.keys.mac("github login", &parts).to_vec(),
        b64(&app.keys.mac("github verifier", &parts)),
    )
}

pub(crate) async fn begin(
    app: &App,
    parts: &Parts,
    browser: &str,
    caller: Option<&Caller>,
    path: &str,
) -> Result<String, ErrorCode> {
    auth::throttle(app, parts, "github", 60)?;
    let ws = app.home().await?.ok_or(Forbidden)?;
    if !configured(app) || caller.is_some_and(|c| c.principal.workspace != ws) {
        return Err(Forbidden);
    }
    let mut tx = app.scoped(ws, Id::nil()).await?;
    let org = organization(&mut tx, ws).await?.ok_or(Forbidden)?;
    auth::purge(&mut tx, ws).await?;
    let state = b64(&random::<32>());
    let (digest, verifier) = proof(app, &state, browser);
    sqlx::query(
        "INSERT INTO auth_challenges(workspace_id,kind,actor_id,purpose,client_id,
                                      lookup_digest,expires_at)
         VALUES($1,'oauth_state',$2,$3,$4,$5,clock_timestamp()+interval '10 minutes')",
    )
    .bind(ws)
    .bind(caller.map(|c| c.principal.actor))
    .bind(format!("github:{path}"))
    .bind(org.revision.to_string())
    .bind(digest)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let address = Url::parse_with_params(
        &format!("{}/login/oauth/authorize", web(app)),
        [
            (
                "client_id",
                app.config.github_client_id.as_deref().ok_or(Forbidden)?,
            ),
            (
                "redirect_uri",
                &format!("{}{CALLBACK}", app.core.public_origin),
            ),
            ("state", &state),
            ("scope", "read:org user:email"),
            ("code_challenge", &b64(&sha256(verifier.as_bytes()))),
            ("code_challenge_method", "S256"),
        ],
    )
    .map_err(|_| Unavailable)?;
    Ok(address.into())
}

#[derive(serde::Serialize, Deserialize)]
struct Tokens {
    access: String,
    refresh: Option<String>,
    until: Option<i64>,
}

impl Drop for Tokens {
    fn drop(&mut self) {
        self.access.zeroize();
        self.refresh.zeroize();
    }
}

async fn exchange(app: &App, fields: &[(&str, &str)]) -> Result<Tokens, ErrorCode> {
    #[derive(Deserialize)]
    struct Reply {
        access_token: Option<String>,
        refresh_token: Option<String>,
        expires_in: Option<u32>,
        error: Option<String>,
    }
    let mut form = fields.to_vec();
    form.push((
        "client_id",
        app.config.github_client_id.as_deref().ok_or(Unavailable)?,
    ));
    form.push((
        "client_secret",
        app.config
            .github_client_secret
            .as_deref()
            .ok_or(Unavailable)?,
    ));
    let response = HTTP
        .post(format!("{}/login/oauth/access_token", web(app)))
        .header("accept", "application/json")
        .form(&form)
        .send()
        .await
        .map_err(|_| Unavailable)?;
    let status = response.status();
    if status.is_server_error() || status.as_u16() == 429 {
        return Err(Unavailable);
    }
    let refreshing = fields.iter().any(|(key, _)| *key == "refresh_token");
    if refreshing && status.is_client_error() {
        return Err(Unauthenticated);
    }
    let bytes = Zeroizing::new(whole(response).await.map_err(|_| Unavailable)?);
    let reply: Reply = serde_json::from_slice(&bytes).map_err(|_| Unavailable)?;
    match reply.error.as_deref() {
        Some("temporarily_unavailable" | "server_error") => return Err(Unavailable),
        Some(_) if refreshing => return Err(Unauthenticated),
        Some("bad_verification_code") => return Err(Expired),
        Some(_) => return Err(Unavailable),
        None if !status.is_success() => return Err(Unavailable),
        None => {}
    }
    Ok(Tokens {
        access: reply
            .access_token
            .filter(|s| !s.is_empty())
            .ok_or(Unavailable)?,
        refresh: reply.refresh_token,
        until: reply
            .expires_in
            .map(|ttl| chrono::Utc::now().timestamp() + i64::from(ttl)),
    })
}

/// Only the first sign-in may find a person by address. Never guess between
/// two people or take a privileged account by matching an address.
async fn first(
    tx: &mut Tx<'_>,
    ws: Id,
    user: &Account,
    addresses: &[String],
) -> Result<(Id, bool), ErrorCode> {
    let removed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM removed_logins
        WHERE workspace_id=$1 AND lower(email)=ANY($2))",
    )
    .bind(ws)
    .bind(addresses)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if removed {
        return Err(Forbidden);
    }
    let matches: Vec<(Id, String, bool)> = sqlx::query_as(&format!(
        "SELECT a.id,a.role,{} FROM actors a
        WHERE a.workspace_id=$1 AND a.kind='human' AND (lower(a.verified_email)=ANY($2)
        OR EXISTS(SELECT FROM invites i WHERE i.workspace_id=$1 AND i.actor_id=a.id
        AND i.email=ANY($2) AND i.revoked_at IS NULL AND i.accepted_at IS NULL))",
        welcome_sql("a")
    ))
    .bind(ws)
    .bind(addresses)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    if let [(actor, role, true)] = matches.as_slice() {
        if matches!(role.as_str(), "owner" | "admin") {
            return Err(TargetMismatch);
        }
        let address: Option<String> = sqlx::query_scalar(
            "UPDATE invites SET revoked_at=clock_timestamp()
            WHERE workspace_id=$1 AND actor_id=$2 AND accepted_at IS NULL AND revoked_at IS NULL
            AND expires_at>clock_timestamp() AND email=ANY($3) RETURNING email",
        )
        .bind(ws)
        .bind(actor)
        .bind(addresses)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if let Some(email) = address {
            sqlx::query(
                "UPDATE actors SET verified_email=$3,rev=rev+1,updated_at=clock_timestamp()
                 WHERE workspace_id=$1 AND id=$2 AND verified_email IS NULL",
            )
            .bind(ws)
            .bind(actor)
            .bind(email)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        }
        let joined: bool = sqlx::query_scalar(
            "SELECT verified_email IS NOT NULL FROM actors WHERE workspace_id=$1 AND id=$2",
        )
        .bind(ws)
        .bind(actor)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        return joined.then_some((*actor, false)).ok_or(InvalidTransition);
    }
    if !matches.is_empty() {
        return Err(TargetMismatch);
    }
    let actor = Id::new_v4();
    sqlx::query(
        "INSERT INTO actors(workspace_id,id,name,handle,kind,role,verified_email)
         VALUES($1,$2,$3,CASE WHEN EXISTS(SELECT FROM actors WHERE workspace_id=$1 AND handle=$4)
           THEN $4||'-'||left($2::uuid::text,8) ELSE $4 END,'human','member',$5)",
    )
    .bind(ws)
    .bind(actor)
    .bind(&user.login)
    .bind(auth::handle(&user.login))
    .bind(addresses.first())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok((actor, true))
}

pub(crate) async fn finish(
    app: &App,
    parts: &Parts,
    browser: &str,
    caller: Option<&Caller>,
    state: &str,
    code: Option<&str>,
) -> Result<(String, Option<HeaderValue>), ErrorCode> {
    let ws = app.home().await?.ok_or(Expired)?;
    if !configured(app) || caller.is_some_and(|c| c.principal.workspace != ws) {
        return Err(Expired);
    }
    let (digest, verifier) = proof(app, state, browser);
    let mut tx = app.scoped(ws, Id::nil()).await?;
    let org = organization(&mut tx, ws).await?.ok_or(Expired)?;
    let purpose: String = sqlx::query_scalar(
        "UPDATE auth_challenges SET state='consumed',consumed_at=clock_timestamp()
        WHERE workspace_id=$1 AND kind='oauth_state' AND lookup_digest=$2 AND state='pending'
        AND expires_at>clock_timestamp() AND client_id=$3 AND actor_id IS NOT DISTINCT FROM $4
        AND purpose LIKE 'github:%' RETURNING purpose",
    )
    .bind(ws)
    .bind(digest)
    .bind(org.revision.to_string())
    .bind(caller.map(|c| c.principal.actor))
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(Expired)?;
    tx.commit().await.map_err(db)?;
    let path = purpose.strip_prefix("github:").ok_or(Expired)?;
    let token = exchange(
        app,
        &[
            ("code", code.ok_or(Expired)?),
            ("code_verifier", &verifier),
            (
                "redirect_uri",
                &format!("{}{CALLBACK}", app.core.public_origin),
            ),
        ],
    )
    .await?;
    let user: Account = get(app, "/user", Some(&token.access)).await?;
    if user.id <= 0 || zack_i18n::github::login(&user.login).is_none() {
        return Err(Unavailable);
    }
    let known: Option<Id> =
        sqlx::query_scalar("SELECT id FROM github_sign_ins WHERE workspace_id=$1 AND github_id=$2")
            .bind(ws)
            .bind(user.id)
            .fetch_optional(&mut *app.scoped(ws, Id::nil()).await?)
            .await
            .map_err(db)?;
    if let Err(error) = membership(app, ws, &org, &token.access).await {
        if let Some(id) = known {
            match observe(app, ws, org.revision, id, Err(error)).await {
                Ok(_) | Err(Expired) => (),
                Err(code) => return Err(code),
            }
        }
        return Err(if error == Unauthenticated {
            Forbidden
        } else {
            error
        });
    }
    // A change to an address never moves a known GitHub ID to another person.
    let mut addresses = Vec::new();
    if caller.is_none() && known.is_none() {
        let mut emails: Vec<Address> =
            get(app, "/user/emails?per_page=100", Some(&token.access)).await?;
        emails.sort_by_key(|e| !e.primary);
        addresses.extend(
            emails
                .into_iter()
                .filter(|e| e.verified)
                .filter_map(|e| auth::address(&e.email).ok()),
        );
    }
    let mut tx = match caller {
        Some(c) => locked(app, c, false).await?,
        None => {
            let mut tx = app.scoped(ws, Id::nil()).await?;
            oauth::lock_workspace(&mut tx, ws).await?;
            tx
        }
    };
    if !organization(&mut tx, ws)
        .await?
        .is_some_and(|current| current.revision == org.revision)
    {
        return Err(Expired);
    }
    // Without an email there is no other way back after the organization
    // is re-enabled. Only the same numeric GitHub ID may return.
    let prior: Option<(Id, bool, bool)> = sqlx::query_as(
        "SELECT g.actor_id,g.status='removed',g.status='disconnected' AND a.verified_email IS NOT NULL
         FROM github_sign_ins g JOIN actors a ON a.workspace_id=g.workspace_id AND a.id=g.actor_id
         WHERE g.workspace_id=$1 AND g.github_id=$2",
    )
    .bind(ws)
    .bind(user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let (actor, mut created) = match (caller, prior) {
        (_, Some((_, true, _))) => return Err(Forbidden),
        (Some(c), Some((actor, ..))) if actor != c.principal.actor => return Err(TargetMismatch),
        (Some(c), _) => (c.principal.actor, false),
        (None, Some((_, _, true))) => return Err(TargetMismatch),
        (None, Some((actor, ..))) => (actor, false),
        (None, None) if known.is_none() => first(&mut tx, ws, &user, &addresses).await?,
        (None, None) => return Err(Expired),
    };
    if caller.is_some() {
        // Another account may replace one this person explicitly disconnected.
        created = sqlx::query_scalar(
            "DELETE FROM github_sign_ins
            WHERE workspace_id=$1 AND actor_id=$2 AND status='disconnected' AND github_id<>$3
            RETURNING created_actor",
        )
        .bind(ws)
        .bind(actor)
        .bind(user.id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .unwrap_or(false);
    }
    let allowed: bool = sqlx::query_scalar(&format!(
        "SELECT EXISTS(SELECT FROM actors a WHERE a.workspace_id=$1 AND a.id=$2
         AND a.kind='human' AND {} AND NOT EXISTS(SELECT FROM github_sign_ins
         WHERE workspace_id=$1 AND actor_id=$2 AND github_id<>$3))",
        welcome_sql("a")
    ))
    .bind(ws)
    .bind(actor)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    if !allowed {
        return Err(TargetMismatch);
    }
    let id = Id::new_v4();
    let envelope = sealed(root(app)?, &binding(ws, actor, id, ACCOUNT), &token)?;
    sqlx::query(
        "INSERT INTO github_sign_ins(workspace_id,actor_id,id,github_id,login,status,epoch,envelope,created_actor)
        VALUES($1,$2,$3,$4,$5,'active',$6,$7,$8) ON CONFLICT(workspace_id,github_id) DO UPDATE SET
        id=$3,login=$5,status='active',epoch=$6,envelope=$7,checked_at=clock_timestamp(),
        last_success_at=clock_timestamp()",
    )
    .bind(ws)
    .bind(actor)
    .bind(id)
    .bind(user.id)
    .bind(user.login)
    .bind(envelope.epoch)
    .bind(envelope.parts())
    .bind(created)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    let cookie = if caller.is_none() {
        Some(auth::open_browser_session(app, parts, &mut tx, ws, actor).await?)
    } else {
        None
    };
    let op = if caller.is_some() {
        "github.link"
    } else {
        "github.sign_in"
    };
    let hint = oauth::record(
        &mut tx,
        ws,
        actor,
        caller.map(|c| c.principal.connection),
        op,
        &[("actor", actor)],
    )
    .await?;
    tx.commit().await.map_err(db)?;
    app.core.publish_hint(hint);
    Ok((path.to_owned(), cookie))
}

pub(crate) async fn rewrap(
    tx: &mut Tx<'_>,
    ws: Id,
    old: &VaultRoot,
    new: &VaultRoot,
) -> Result<u64, ErrorCode> {
    let rows =
        sqlx::query("SELECT * FROM github_sign_ins WHERE workspace_id=$1 AND epoch=$2 FOR UPDATE")
            .bind(ws)
            .bind(old.epoch() as i64)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
    for row in &rows {
        let id: Id = row.get("id");
        let b = binding(ws, row.get("actor_id"), id, ACCOUNT);
        let token: Tokens = opened(old, &b, row)?;
        let envelope = sealed(new, &b, &token)?;
        sqlx::query(
            "UPDATE github_sign_ins SET epoch=$3,envelope=$4 WHERE workspace_id=$1 AND id=$2",
        )
        .bind(ws)
        .bind(id)
        .bind(envelope.epoch)
        .bind(envelope.parts())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    Ok(rows.len() as u64)
}

/// Before admitting somebody, compare with the current binding under the workspace lock.
pub(crate) struct Checked(Option<Id>);

impl Checked {
    pub(crate) async fn confirm(self, tx: &mut Tx<'_>, ws: Id, actor: Id) -> Result<(), ErrorCode> {
        let current: Option<(Id, bool)> = sqlx::query_as(
            "SELECT id,envelope IS NOT NULL FROM github_sign_ins
             WHERE workspace_id=$1 AND actor_id=$2 AND status<>'disconnected'",
        )
        .bind(ws)
        .bind(actor)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if current == self.0.map(|id| (id, true)) {
            Ok(())
        } else {
            Err(Unauthenticated)
        }
    }
}

pub(crate) async fn check(app: &App, ws: Id, actor: Id) -> Result<Checked, ErrorCode> {
    let mut tx = app.scoped(ws, Id::nil()).await?;
    let Some(row) = sqlx::query(
        "SELECT * FROM github_sign_ins
        WHERE workspace_id=$1 AND actor_id=$2 AND status<>'disconnected' FOR UPDATE",
    )
    .bind(ws)
    .bind(actor)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    else {
        return Ok(Checked(None));
    };
    if row.get::<Option<i64>, _>("epoch").is_none() {
        return Err(Forbidden);
    }
    let org = organization(&mut tx, ws).await?.ok_or(Unauthenticated)?;
    let id: Id = row.get("id");
    let b = binding(ws, actor, id, ACCOUNT);
    let mut token: Tokens = opened(root(app)?, &b, &row)?;
    // As with Google, serialize rotation on this row only. A refresh token
    // is good once. Save its successor before checking membership.
    if token
        .until
        .is_some_and(|t| t <= chrono::Utc::now().timestamp() + 300)
    {
        let refreshed = match token.refresh.as_deref() {
            Some(refresh) => {
                exchange(
                    app,
                    &[("grant_type", "refresh_token"), ("refresh_token", refresh)],
                )
                .await
            }
            None => Err(Unauthenticated),
        };
        token = match refreshed {
            Ok(next) => next,
            Err(error) => {
                drop(tx);
                return observe(app, ws, org.revision, id, Err(error)).await;
            }
        };
        let envelope = sealed(root(app)?, &b, &token)?;
        sqlx::query(
            "UPDATE github_sign_ins SET epoch=$3,envelope=$4 WHERE workspace_id=$1 AND id=$2",
        )
        .bind(ws)
        .bind(id)
        .bind(envelope.epoch)
        .bind(envelope.parts())
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    }
    tx.commit().await.map_err(db)?;
    let result = membership(app, ws, &org, &token.access).await;
    observe(app, ws, org.revision, id, result).await
}

async fn observe(
    app: &App,
    ws: Id,
    revision: Id,
    id: Id,
    result: Result<(), ErrorCode>,
) -> Result<Checked, ErrorCode> {
    let mut tx = app.scoped(ws, Id::nil()).await?;
    oauth::lock_workspace(&mut tx, ws).await?;
    // A lost reply can spend a single-use refresh token. Only a successful
    // membership check starts another day, never an unsuccessful retry.
    let result = if result == Err(Unauthenticated) {
        let stale: bool = sqlx::query_scalar(
            "SELECT last_success_at <= clock_timestamp() - interval '24 hours'
             FROM github_sign_ins WHERE workspace_id=$1 AND id=$2",
        )
        .bind(ws)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or(Expired)?;
        Err(if stale { Forbidden } else { Unavailable })
    } else {
        result
    };
    let status = match result {
        Ok(()) => "active",
        Err(Forbidden) => "refused",
        Err(_) => "unavailable",
    };
    let changed: Option<Id> = sqlx::query_scalar(
        "UPDATE github_sign_ins SET status=$3,checked_at=clock_timestamp(),
         last_success_at=CASE WHEN $3='active' THEN clock_timestamp() ELSE last_success_at END,
         epoch=CASE WHEN $3='refused' THEN NULL ELSE epoch END,
         envelope=CASE WHEN $3='refused' THEN NULL ELSE envelope END
         WHERE workspace_id=$1 AND id=$2 AND envelope IS NOT NULL
           AND EXISTS(SELECT FROM github_organizations WHERE workspace_id=$1 AND revision=$4)
         RETURNING actor_id",
    )
    .bind(ws)
    .bind(id)
    .bind(status)
    .bind(revision)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let actor = changed.ok_or(Expired)?;
    if status != "refused" {
        tx.commit().await.map_err(db)?;
        return result.map(|()| Checked(Some(id)));
    }
    let all: Vec<Id> = sqlx::query_scalar(
        "SELECT id FROM actors WHERE workspace_id=$1 AND (id=$2 OR owner_id=$2)",
    )
    .bind(ws)
    .bind(actor)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let ended = crate::people::end_sign_ins(&mut tx, ws, &all).await?;
    sqlx::query(
        "UPDATE auth_challenges SET state='denied'
        WHERE workspace_id=$1 AND actor_id=ANY($2) AND state IN ('pending','authorized')
          AND kind IN ('device','otp')",
    )
    .bind(ws)
    .bind(&all)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    let subjects: Vec<_> = all.into_iter().map(|a| ("actor", a)).collect();
    let hint = oauth::record(&mut tx, ws, actor, None, "github.refused", &subjects).await?;
    tx.commit().await.map_err(db)?;
    ended
        .into_iter()
        .for_each(|connection| app.forget(connection));
    app.core.publish_hint(hint);
    Err(Forbidden)
}

pub(crate) async fn sweep(app: &App) -> Result<(), ErrorCode> {
    let Some(ws) = app.home().await? else {
        return Ok(());
    };
    let actors: Vec<Id> = sqlx::query_scalar(
        "SELECT actor_id FROM github_sign_ins WHERE workspace_id=$1 AND envelope IS NOT NULL",
    )
    .bind(ws)
    .fetch_all(&mut *app.scoped(ws, Id::nil()).await?)
    .await
    .map_err(db)?;
    for actor in actors {
        if let Err(error) = check(app, ws, actor).await
            && !matches!(error, Forbidden | Expired)
        {
            tracing::warn!(?error,%actor,"GitHub membership check postponed");
        }
    }
    Ok(())
}
