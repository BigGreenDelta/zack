//! The sign-ins of people at Google: one entry of this Zack at Google for the company, and for every person
//! one sign-in for each purpose, sealed. Whoever reads something there asks [`token`] and nothing else.
//!
//! Every purpose only looks. A sign-in for the files does not open the mail, and nobody but the server ever
//! has a token. What it opens for whom is not decided here.
use crate::{
    App,
    auth::Caller,
    db,
    hub::{
        Trouble,
        account::{BEGUN, barred, binding, opened, root, sealed, whole},
        setup::administers,
    },
    keys::{b64, random, sha256, unb64},
    oauth,
};
use chrono::{TimeDelta, Utc};
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use std::{sync::Arc, time::Duration};
use zack_core::Tx;
use zack_proto::{ErrorCode, Id, Secret, Time};
use zack_vault::VaultRoot;
use zeroize::Zeroizing;

/// Where Google sends the browser back to, for every purpose.
pub(crate) const CALLBACK: &str = "/google/callback";
const ISSUER: &str = "https://accounts.google.com";
const SIGN_IN: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const REVOKE: &str = "https://oauth2.googleapis.com/revoke";
const LONGEST: Duration = Duration::from_secs(15);

/// The names that the vault binds to. `vault.rs` checks them too.
const CLIENT: &str = "google client";
const ACCOUNT: &str = "google account";

/// What a sign-in is for. Each person signs in for each one on its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Purpose {
    /// Reads mail, for the agents of the person.
    Mail,
    /// Reads the files of Drive.
    Files,
}
impl Purpose {
    pub const ALL: [Self; 2] = [Self::Mail, Self::Files];
    /// In the database and in addresses.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Mail => "mail",
            Self::Files => "files",
        }
    }
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|purpose| purpose.slug() == slug)
    }
    /// The page that needs it, where the person comes back to.
    pub fn page(self) -> &'static str {
        match self {
            Self::Mail => "/tools/gmail",
            Self::Files => "/folders",
        }
    }
    /// The one thing it may do at Google.
    fn scope(self) -> &'static str {
        match self {
            Self::Mail => "https://www.googleapis.com/auth/gmail.readonly",
            Self::Files => "https://www.googleapis.com/auth/drive.readonly",
        }
    }
}

/// What a sign-in keeps, sealed as one.
#[derive(Serialize, Deserialize)]
struct Account {
    refresh: String,
    access: String,
    until: Time,
}
impl Account {
    fn token(&self, rejected: Option<&Zeroizing<String>>) -> Option<Zeroizing<String>> {
        let token = Zeroizing::new(self.access.clone());
        let lasts = self.until > Utc::now() + TimeDelta::seconds(60);
        (lasts && rejected != Some(&token)).then_some(token)
    }
}
/// A sign-in as its person sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SignedIn {
    pub email: String,
    /// Google ended it, so the person has to sign in again.
    pub ended: bool,
}

/// What Zack is known as at Google. The id is no secret.
pub(crate) async fn client(tx: &mut Tx<'_>, workspace: Id) -> Result<Option<String>, ErrorCode> {
    sqlx::query_scalar("SELECT client_id FROM google_clients WHERE workspace_id=$1")
        .bind(workspace)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)
}
/// An owner or admin enters what Google gave them. Another id ends every sign-in, since Google knows them by it.
pub(crate) async fn set_client(
    app: &App,
    caller: &Caller,
    id: &str,
    secret: &Secret,
) -> Result<(), ErrorCode> {
    let id = id.trim();
    let named = id.strip_suffix(".apps.googleusercontent.com");
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if !named.is_some_and(|name| (1..=150).contains(&name.len()) && name.chars().all(plain))
        || !(8..=200).contains(&secret.expose().trim().len())
    {
        return Err(ErrorCode::InvalidInput);
    }
    let p = caller.principal;
    let secret = secret.expose().trim();
    let envelope = sealed(root(app)?, &client_binding(p.workspace), &secret)?;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    oauth::lock_workspace(&mut tx, p.workspace).await?;
    administers(&mut tx, p).await?;
    sqlx::query("DELETE FROM google_accounts WHERE workspace_id=$1 AND EXISTS(SELECT FROM google_clients WHERE workspace_id=$1 AND client_id<>$2)")
        .bind(p.workspace)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    sqlx::query(
        "INSERT INTO google_clients(workspace_id,client_id,set_by,epoch,envelope) VALUES($1,$2,$3,$4,$5)
         ON CONFLICT(workspace_id) DO UPDATE SET client_id=EXCLUDED.client_id,set_by=EXCLUDED.set_by,
           set_at=clock_timestamp(),epoch=EXCLUDED.epoch,envelope=EXCLUDED.envelope",
    )
    .bind(p.workspace)
    .bind(id)
    .bind(p.actor)
    .bind(envelope.epoch)
    .bind(envelope.parts())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    done(app, tx, caller, "google.client").await
}
async fn done(app: &App, mut tx: Tx<'_>, caller: &Caller, op: &str) -> Result<(), ErrorCode> {
    let p = caller.principal;
    let (by, subject) = (Some(p.connection), [("actor", p.actor)]);
    let hint = oauth::record(&mut tx, p.workspace, p.actor, by, op, &subject).await?;
    tx.commit().await.map_err(db)?;
    app.core.publish_hint(hint);
    Ok(())
}
async fn whole_client(
    app: &App,
    tx: &mut Tx<'_>,
    workspace: Id,
) -> Result<Option<(String, Zeroizing<String>)>, ErrorCode> {
    let row =
        sqlx::query("SELECT client_id,epoch,envelope FROM google_clients WHERE workspace_id=$1")
            .bind(workspace)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let secret: String = opened(root(app)?, &client_binding(workspace), &row)?;
    Ok(Some((row.get("client_id"), secret.into())))
}
fn client_binding(workspace: Id) -> zack_vault::crypto::Binding<'static> {
    binding(workspace, workspace, workspace, CLIENT)
}

/// The sign-in of one person for one purpose.
pub(crate) async fn signed_in(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    purpose: Purpose,
) -> Result<Option<SignedIn>, ErrorCode> {
    let row = sqlx::query(
        "SELECT email,refused FROM google_accounts WHERE workspace_id=$1 AND actor_id=$2 AND purpose=$3",
    )
    .bind(workspace)
    .bind(person)
    .bind(purpose.slug())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    Ok(row.map(|row| SignedIn {
        email: row.get("email"),
        ended: row.get("refused"),
    }))
}

/// Starts a sign-in and returns the page of Google where the person allows it. `NotFound` without the
/// entry of [`set_client`].
pub(crate) async fn begin(
    app: &App,
    caller: &Caller,
    purpose: Purpose,
) -> Result<String, ErrorCode> {
    let p = caller.principal;
    let family = caller.family.ok_or(ErrorCode::Forbidden)?;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let id = client(&mut tx, p.workspace)
        .await?
        .ok_or(ErrorCode::NotFound)?;
    let (state, verifier) = (b64(&random::<32>()), b64(&random::<48>()));
    let b = binding(p.workspace, p.actor, family, BEGUN);
    let envelope = sealed(root(app)?, &b, &verifier)?;
    sqlx::query("DELETE FROM hub_sign_ins WHERE workspace_id=$1 AND expires_at<clock_timestamp()")
        .bind(p.workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    sqlx::query(
        "INSERT INTO hub_sign_ins(workspace_id,state_digest,slug,actor_id,family_id,epoch,envelope,expires_at)
         VALUES($1,$2,'google/'||$3,$4,$5,$6,$7,clock_timestamp()+interval '10 minutes')",
    )
    .bind(p.workspace)
    .bind(sha256(state.as_bytes()).as_slice())
    .bind(purpose.slug())
    .bind(p.actor)
    .bind(family)
    .bind(envelope.epoch)
    .bind(envelope.parts())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let redirect = format!("{}{CALLBACK}", app.core.public_origin);
    let challenge = b64(&sha256(verifier.as_bytes()));
    let scope = format!("openid email {}", purpose.scope());
    let asked = [
        ("client_id", id.as_str()),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("scope", &scope),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        // Without both, Google gives nothing to renew a sign-in with.
        ("access_type", "offline"),
        ("prompt", "consent"),
    ];
    let address = Url::parse_with_params(SIGN_IN, asked).map_err(|_| ErrorCode::Unavailable)?;
    Ok(address.into())
}

/// The browser came back. Only the person who began it, in the same browser, once. `Expired` for
/// everybody else. The purpose comes back also when it did not work.
pub(crate) async fn finish(
    app: &App,
    caller: &Caller,
    state: &str,
    code: Option<&str>,
    issuer: Option<&str>,
) -> Result<(Purpose, Result<(), Trouble>), ErrorCode> {
    let p = caller.principal;
    let family = caller.family.ok_or(ErrorCode::Forbidden)?;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let row = sqlx::query(
        "DELETE FROM hub_sign_ins WHERE workspace_id=$1 AND state_digest=$2 AND actor_id=$3
           AND family_id=$4 AND expires_at>clock_timestamp() AND slug LIKE 'google/%'
         RETURNING substr(slug,8) AS purpose,epoch,envelope",
    )
    .bind(p.workspace)
    .bind(sha256(state.as_bytes()).as_slice())
    .bind(p.actor)
    .bind(family)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(ErrorCode::Expired)?;
    let purpose = Purpose::from_slug(row.get("purpose")).ok_or(ErrorCode::Expired)?;
    let b = binding(p.workspace, p.actor, family, BEGUN);
    let verifier: Zeroizing<String> = opened::<String>(root(app)?, &b, &row)?.into();
    let client = whole_client(app, &mut tx, p.workspace).await?;
    tx.commit().await.map_err(db)?;
    let (Some((id, secret)), Some(code)) = (client, code) else {
        // The person pressed Cancel over there.
        return Ok((purpose, Err(Trouble::SignIn)));
    };
    if issuer.is_some_and(|issuer| issuer != ISSUER) {
        return Ok((purpose, Err(Trouble::SignIn)));
    }
    let redirect = format!("{}{CALLBACK}", app.core.public_origin);
    let sent = [
        ("grant_type", "authorization_code"),
        ("client_id", &id),
        ("client_secret", &secret),
        ("code", code),
        ("code_verifier", &verifier),
        ("redirect_uri", &redirect),
    ];
    let answer = match ask(app, TOKEN, &sent).await {
        Ok(answer) => answer,
        Err(trouble) => return Ok((purpose, Err(trouble))),
    };
    let kept = match allowed(&answer, purpose) {
        Some((account, email)) => keep(app, caller, &id, purpose, &account, &email).await,
        None => Err(Trouble::SignIn),
    };
    Ok((purpose, kept))
}
/// Everything of the answer that is kept. Nothing when the person left a box unticked over there.
fn allowed(answer: &Value, purpose: Purpose) -> Option<(Account, String)> {
    let scopes = answer["scope"].as_str()?;
    if !scopes.split(' ').any(|scope| scope == purpose.scope()) {
        return None;
    }
    // It came from Google itself, over TLS and for our secret, so its signature says nothing new.
    let who = answer["id_token"].as_str()?.split('.').nth(1)?;
    let who: Value = serde_json::from_slice(&unb64(who)?).ok()?;
    let email = who["email"].as_str().filter(|email| email.len() <= 254)?;
    Some((
        Account {
            refresh: answer["refresh_token"].as_str()?.into(),
            access: answer["access_token"].as_str()?.into(),
            until: until(answer),
        },
        email.into(),
    ))
}
fn until(answer: &Value) -> Time {
    let lasts = answer["expires_in"].as_u64().unwrap_or(0).min(86_400);
    Utc::now() + TimeDelta::seconds(lasts as i64)
}
async fn keep(
    app: &App,
    caller: &Caller,
    client: &str,
    purpose: Purpose,
    account: &Account,
    email: &str,
) -> Result<(), Trouble> {
    let p = caller.principal;
    let id = Id::new_v4();
    let b = binding(p.workspace, p.actor, id, ACCOUNT);
    let envelope = sealed(root(app)?, &b, account)?;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    oauth::lock_workspace(&mut tx, p.workspace).await?;
    forget(&mut tx, p.workspace, purpose, Some(p.actor)).await?;
    // They may have been removed while they were at Google, or the entry was replaced.
    let kept = sqlx::query(
        "INSERT INTO google_accounts(workspace_id,id,actor_id,purpose,email,epoch,envelope)
         SELECT $1,$2,$3,$4,$5,$6,$7 FROM actors a JOIN google_clients c ON c.workspace_id=a.workspace_id
         WHERE a.workspace_id=$1 AND a.id=$3 AND a.kind='human' AND a.enabled AND a.archived_at IS NULL
           AND c.client_id=$8",
    )
    .bind(p.workspace)
    .bind(id)
    .bind(p.actor)
    .bind(purpose.slug())
    .bind(email)
    .bind(envelope.epoch)
    .bind(envelope.parts())
    .bind(client)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    if kept.rows_affected() == 0 {
        return Err(Trouble::SignIn);
    }
    Ok(done(app, tx, caller, "google.sign_in").await?)
}

/// A token of this person for this purpose that works now. `rejected` is one that Google refused a moment
/// ago. `SignIn` when the person has to sign in. Every other trouble goes away without them.
pub(crate) async fn token(
    app: &Arc<App>,
    workspace: Id,
    person: Id,
    purpose: Purpose,
    rejected: Option<&Zeroizing<String>>,
) -> Result<Zeroizing<String>, Trouble> {
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    let (id, account) = load(app, &mut tx, workspace, person, purpose, false).await?;
    drop(tx);
    if let Some(token) = account.token(rejected) {
        return Ok(token);
    }
    // One of them renews it, the others wait and read it.
    let turn = app.hub.renewal(id).lock_owned().await;
    let (app, rejected) = (app.clone(), rejected.cloned());
    // In a task of its own, so that a new token is saved even when nobody waits for it any more.
    tokio::spawn(async move {
        let _turn = turn;
        renewed(&app, workspace, person, purpose, rejected.as_ref()).await
    })
    .await
    .map_err(|_| ErrorCode::Unavailable)?
}
async fn renewed(
    app: &App,
    workspace: Id,
    person: Id,
    purpose: Purpose,
    rejected: Option<&Zeroizing<String>>,
) -> Result<Zeroizing<String>, Trouble> {
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    // Another server that renews it at the same moment waits here.
    let (id, mut account) = load(app, &mut tx, workspace, person, purpose, true).await?;
    if let Some(token) = account.token(rejected) {
        return Ok(token);
    }
    let client = whole_client(app, &mut tx, workspace).await?;
    let (client, secret) = client.ok_or(Trouble::SignIn)?;
    let sent = [
        ("grant_type", "refresh_token"),
        ("client_id", &*client),
        ("client_secret", &secret),
        ("refresh_token", &account.refresh),
    ];
    let answer = match ask(app, TOKEN, &sent).await {
        Ok(answer) => answer,
        Err(trouble) => {
            if matches!(trouble, Trouble::SignIn) {
                sqlx::query(
                    "UPDATE google_accounts SET refused=true WHERE workspace_id=$1 AND id=$2",
                )
                .bind(workspace)
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
                tx.commit().await.map_err(db)?;
                tracing::warn!(purpose = purpose.slug(), "Google ended a sign-in");
            }
            return Err(match trouble {
                Trouble::Rejected(_) => Trouble::Away,
                trouble => trouble,
            });
        }
    };
    account.access = answer["access_token"].as_str().ok_or(Trouble::Away)?.into();
    account.until = until(&answer);
    // Google sends another one only when it replaces the old one.
    if let Some(refresh) = answer["refresh_token"].as_str() {
        account.refresh = refresh.into();
    }
    let envelope = sealed(
        root(app)?,
        &binding(workspace, person, id, ACCOUNT),
        &account,
    )?;
    let (epoch, parts) = (envelope.epoch, envelope.parts());
    let mut last = kept(tx, workspace, id, epoch, &parts).await;
    // Google may have replaced the old one, so this one must not get lost.
    for _ in 0..2 {
        if last.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        last = match app.scoped(workspace, Id::nil()).await {
            Ok(tx) => kept(tx, workspace, id, epoch, &parts).await,
            Err(code) => Err(code),
        };
    }
    last?;
    Ok(Zeroizing::new(account.access))
}
async fn load(
    app: &App,
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    purpose: Purpose,
    lock: bool,
) -> Result<(Id, Account), Trouble> {
    let lock = if lock { " FOR UPDATE" } else { "" };
    let row = sqlx::query(&format!(
        "SELECT id,epoch,envelope FROM google_accounts
         WHERE workspace_id=$1 AND actor_id=$2 AND purpose=$3 AND NOT refused{lock}"
    ))
    .bind(workspace)
    .bind(person)
    .bind(purpose.slug())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(Trouble::SignIn)?;
    let id = row.get("id");
    let account = opened(root(app)?, &binding(workspace, person, id, ACCOUNT), &row)?;
    Ok((id, account))
}
async fn save(
    tx: &mut Tx<'_>,
    workspace: Id,
    id: Id,
    epoch: i64,
    parts: &[Vec<u8>],
) -> Result<(), ErrorCode> {
    sqlx::query("UPDATE google_accounts SET epoch=$3,envelope=$4 WHERE workspace_id=$1 AND id=$2")
        .bind(workspace)
        .bind(id)
        .bind(epoch)
        .bind(parts)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}
async fn kept(
    mut tx: Tx<'_>,
    workspace: Id,
    id: Id,
    epoch: i64,
    parts: &[Vec<u8>],
) -> Result<(), ErrorCode> {
    save(&mut tx, workspace, id, epoch, parts).await?;
    tx.commit().await.map_err(db)
}

/// One request to Google. `SignIn` when the sign-in is over, `Rejected` when it does not take Zack itself.
/// Nothing of the answer gets into an error, since it could repeat the token.
async fn ask(app: &App, url: &str, sent: &[(&str, &str)]) -> Result<Value, Trouble> {
    let request = app.hub.http.post(url).timeout(LONGEST).form(sent);
    let answer = request.send().await.map_err(|error| match barred(&error) {
        true => Trouble::Barred,
        false => Trouble::Away,
    })?;
    let status = answer.status();
    let body = whole(answer).await.map_err(|_| Trouble::Away)?;
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    match status {
        StatusCode::OK => Ok(body),
        // Only this says that the sign-in itself is over. Everything else can be a bad moment.
        _ if body["error"] == "invalid_grant" => Err(Trouble::SignIn),
        // The entry of Zack itself. New sign-ins of people would not help.
        _ if body["error"] == "invalid_client" => {
            tracing::warn!("Google does not take the client of Zack");
            Err(Trouble::Rejected(Zeroizing::default()))
        }
        _ => Err(Trouble::Away),
    }
}

/// The person ends their sign-in. Google hears of it when nothing else of theirs needs it there.
pub(crate) async fn sign_out(
    app: &Arc<App>,
    caller: &Caller,
    purpose: Purpose,
) -> Result<(), ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    oauth::lock_workspace(&mut tx, p.workspace).await?;
    let account = load(app, &mut tx, p.workspace, p.actor, purpose, false)
        .await
        .ok();
    forget(&mut tx, p.workspace, purpose, Some(p.actor)).await?;
    let more: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM google_accounts WHERE workspace_id=$1 AND actor_id=$2)",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    done(app, tx, caller, "google.sign_out").await?;
    // Google ends everything of one person at once, the other purposes as well.
    if let (Some((_, account)), false) = (account, more) {
        let app = app.clone();
        tokio::spawn(async move {
            if ask(&app, REVOKE, &[("token", &account.refresh)])
                .await
                .is_err()
            {
                tracing::warn!("Google did not hear that a sign-in is over");
            }
        });
    }
    Ok(())
}
/// Deletes the sign-ins for a purpose, of one person or of everybody.
pub(crate) async fn forget(
    tx: &mut Tx<'_>,
    workspace: Id,
    purpose: Purpose,
    person: Option<Id>,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "DELETE FROM google_accounts WHERE workspace_id=$1 AND purpose=$2 AND ($3::uuid IS NULL OR actor_id=$3)",
    )
    .bind(workspace)
    .bind(purpose.slug())
    .bind(person)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
/// The sign-ins of people who leave go with them.
pub(crate) async fn leave(tx: &mut Tx<'_>, workspace: Id, actors: &[Id]) -> Result<(), ErrorCode> {
    sqlx::query("DELETE FROM google_accounts WHERE workspace_id=$1 AND actor_id=ANY($2)")
        .bind(workspace)
        .bind(actors)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}
/// Seals all of it under the new root.
pub(crate) async fn rewrap(
    tx: &mut Tx<'_>,
    workspace: Id,
    old: &VaultRoot,
    new: &VaultRoot,
) -> Result<u64, ErrorCode> {
    let rows = sqlx::query(
        "SELECT id,actor_id,epoch,envelope FROM google_accounts
         WHERE workspace_id=$1 AND epoch=$2 FOR UPDATE",
    )
    .bind(workspace)
    .bind(old.epoch() as i64)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for row in &rows {
        let id: Id = row.get("id");
        let b = binding(workspace, row.get("actor_id"), id, ACCOUNT);
        let account: Account = opened(old, &b, row)?;
        let envelope = sealed(new, &b, &account)?;
        let epoch = envelope.epoch;
        save(tx, workspace, id, epoch, &envelope.parts()).await?;
    }
    let client = sqlx::query(
        "SELECT epoch,envelope FROM google_clients WHERE workspace_id=$1 AND epoch=$2 FOR UPDATE",
    )
    .bind(workspace)
    .bind(old.epoch() as i64)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let mut count = rows.len() as u64;
    if let Some(row) = client {
        let b = client_binding(workspace);
        let secret: Zeroizing<String> = opened::<String>(old, &b, &row)?.into();
        let envelope = sealed(new, &b, &*secret)?;
        sqlx::query("UPDATE google_clients SET epoch=$2,envelope=$3 WHERE workspace_id=$1")
            .bind(workspace)
            .bind(envelope.epoch)
            .bind(envelope.parts())
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        count += 1;
    }
    Ok(count)
}
