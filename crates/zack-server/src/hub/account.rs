//! The sign-in of Zack at a service: begun and finished by a person in the browser, sealed in the
//! database, and renewed here. A renewal spends the old token, so there is never more than one.
use super::{Known, Server, SignsIn, Trouble, servers};
use crate::{App, auth::Caller, db, keys::sha256, outside::NotPublic};
use axum::http::Response;
use chrono::Utc;
use reqwest::Url;
use rmcp::transport::auth::{
    AuthError, AuthorizationManager, AuthorizationRequest, AuthorizationSession, CredentialStore,
    InMemoryCredentialStore, InMemoryStateStore, OAuthClientConfig, OAuthHttpClient,
    OAuthHttpClientFuture, OAuthHttpRequest, StateStore, StoredAuthorizationState,
    StoredCredentials,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sqlx::Row;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::time::timeout;
use zack_core::Tx;
use zack_proto::{ErrorCode, Id, Secret};
use zack_vault::{
    VaultRoot,
    crypto::{Binding, Envelope, seal, unseal},
};
use zeroize::Zeroizing;

/// Where a service sends the browser back to.
pub(crate) const CALLBACK: &str = "/tools/callback";
/// The page that says who Zack is, for a service that reads it.
pub(crate) const CLIENT: &str = "/oauth/client.json";
/// The answers of a sign-in server are short.
const LARGEST: usize = 1024 * 1024;
/// Shorter than any lock in the database waits.
const RENEWAL: Duration = Duration::from_secs(10);
const SIGN_IN: Duration = Duration::from_secs(30);

/// The names that the vault binds to. `vault.rs` checks the first one too.
pub(crate) const ACCOUNT: &str = "hub account";
pub(crate) const BEGUN: &str = "hub sign-in";

/// Whether an error came from an address that is not public.
pub(crate) fn barred(error: &(dyn std::error::Error + 'static)) -> bool {
    std::iter::successors(Some(error), |error| error.source()).any(|e| e.is::<NotPublic>())
}

/// Every request of a sign-in. The service names the addresses, so each one is checked.
struct Way {
    http: reqwest::Client,
    barred: AtomicBool,
}
impl Way {
    fn new(app: &App) -> Arc<Self> {
        Arc::new(Self {
            http: app.hub.http.clone(),
            barred: AtomicBool::new(false),
        })
    }
    fn trouble(&self, error: &AuthError) -> Trouble {
        if self.barred.load(Relaxed) {
            return Trouble::Barred;
        }
        match error {
            AuthError::TokenRefreshRejected(_) | AuthError::AuthorizationRequired => {
                Trouble::SignIn
            }
            _ => Trouble::Away,
        }
    }
}
/// The body of an answer in a sign-in.
pub(crate) async fn whole(
    mut answer: reqwest::Response,
) -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
    let mut body = vec![];
    while let Some(piece) = answer.chunk().await? {
        if body.len() + piece.len() > LARGEST {
            return Err("the answer is too large".into());
        }
        body.extend_from_slice(&piece);
    }
    Ok(body)
}
/// A name on the usual port. The lookup then checks where the name leads.
pub(crate) fn plain(url: &Url) -> bool {
    url.scheme() == "https"
        && url.domain().is_some()
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}
impl OAuthHttpClient for Way {
    fn execute(&self, asked: OAuthHttpRequest) -> OAuthHttpClientFuture<'_> {
        Box::pin(async move {
            let (parts, body) = asked.request.into_parts();
            let url = Url::parse(&parts.uri.to_string())?;
            if !plain(&url) {
                self.barred.store(true, Relaxed);
                return Err(NotPublic.into());
            }
            let request = self.http.request(parts.method, url).headers(parts.headers);
            let request = request.timeout(asked.timeout.unwrap_or(SIGN_IN).min(SIGN_IN));
            let answer = request.body(body).send().await.inspect_err(|error| {
                if barred(error) {
                    self.barred.store(true, Relaxed);
                }
            })?;
            let mut reply = Response::builder().status(answer.status());
            if let Some(headers) = reply.headers_mut() {
                *headers = answer.headers().clone();
            }
            Ok(reply.body(whole(answer).await?)?)
        })
    }
}

/// What Zack is known as at a service.
#[derive(Clone, Serialize, Deserialize)]
struct Client {
    id: String,
    secret: Option<String>,
    redirect: String,
}
impl Client {
    fn config(&self) -> OAuthClientConfig {
        let config = OAuthClientConfig::new(&self.id, &self.redirect)
            .with_application_type(kind(&self.redirect));
        match &self.secret {
            Some(secret) => config.with_client_secret(secret),
            None => config,
        }
    }
}
/// A Zack on somebody's own computer is a program to a service, one with an address is a site.
fn kind(address: &str) -> &'static str {
    match address.starts_with("https://") {
        true => "web",
        false => "native",
    }
}
/// What an account keeps, sealed as one.
#[derive(Serialize, Deserialize)]
struct Account {
    client: Client,
    credentials: StoredCredentials,
}
impl Account {
    /// Only what a renewal needs. Some services add whole documents about the person.
    fn new(client: Client, credentials: StoredCredentials) -> Result<Self, ErrorCode> {
        let mut plain = serde_json::to_value(credentials).map_err(|_| ErrorCode::Unavailable)?;
        if let Some(token) = plain["token_response"].as_object_mut() {
            const KEPT: [&str; 5] = [
                "access_token",
                "token_type",
                "expires_in",
                "refresh_token",
                "scope",
            ];
            token.retain(|name, _| KEPT.contains(&name.as_str()));
        }
        Ok(Self {
            client,
            credentials: serde_json::from_value(plain).map_err(|_| ErrorCode::Unavailable)?,
        })
    }
    /// The token, unless it is about to end or is the one that was just refused.
    fn token(&self, rejected: Option<&Zeroizing<String>>) -> Option<Zeroizing<String>> {
        let answer = serde_json::to_value(&self.credentials.token_response).ok()?;
        let token = Zeroizing::new(answer["access_token"].as_str()?.to_owned());
        if let (Some(lasts), Some(since)) = (
            answer["expires_in"].as_u64(),
            self.credentials.token_received_at,
        ) {
            let now = u64::try_from(Utc::now().timestamp()).ok()?;
            let left = (since + lasts).saturating_sub(now);
            if left < (lasts / 2).clamp(1, 30) {
                return None;
            }
        }
        (rejected != Some(&token)).then_some(token)
    }
}
/// What lies in one envelope.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Kept {
    Key { key: String },
    Account(Box<Account>),
}
/// A sign-in on its way through the browser.
#[derive(Serialize, Deserialize)]
struct Begun {
    client: Client,
    state: StoredAuthorizationState,
}

pub(crate) fn binding<'a>(workspace: Id, collection: Id, object: Id, name: &'a str) -> Binding<'a> {
    Binding {
        workspace,
        collection,
        object,
        name,
        version: 1,
        r#use: None,
    }
}
pub(crate) fn sealed(
    root: &VaultRoot,
    b: &Binding<'_>,
    value: &impl Serialize,
) -> Result<Envelope, ErrorCode> {
    let text = serde_json::to_string(value).map_err(|_| ErrorCode::Unavailable)?;
    seal(root, b, &Secret::new(text)?)
}
pub(crate) fn opened<T: DeserializeOwned>(
    root: &VaultRoot,
    b: &Binding<'_>,
    row: &sqlx::postgres::PgRow,
) -> Result<T, ErrorCode> {
    let parts = row.try_get("envelope").map_err(db)?;
    let value = unseal(root, b, &Envelope::from_parts(row.get("epoch"), parts)?)?;
    serde_json::from_str(value.expose()).map_err(|_| ErrorCode::Unavailable)
}
pub(crate) fn root(app: &App) -> Result<&VaultRoot, ErrorCode> {
    app.core.root.as_ref().ok_or(ErrorCode::Unavailable)
}

/// The account that everybody shares, and its id. `lock` keeps others from renewing it meanwhile.
async fn load(
    tx: &mut Tx<'_>,
    root: &VaultRoot,
    workspace: Id,
    server: Id,
    lock: bool,
) -> Result<(Id, Kept), Trouble> {
    let lock = if lock { " FOR UPDATE" } else { "" };
    let row = sqlx::query(&format!(
        "SELECT id,epoch,envelope,refused FROM hub_accounts
         WHERE workspace_id=$1 AND server_id=$2{lock}"
    ))
    .bind(workspace)
    .bind(server)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .filter(|row| !row.get::<bool, _>("refused"))
    .ok_or(Trouble::SignIn)?;
    let id = row.get("id");
    let kept = opened(root, &binding(workspace, server, id, ACCOUNT), &row)?;
    Ok((id, kept))
}
/// A token that works now. `rejected` is one that the service refused a moment ago.
pub(super) async fn token(
    app: &Arc<App>,
    workspace: Id,
    server: &Server,
    rejected: Option<&Zeroizing<String>>,
) -> Result<Zeroizing<String>, Trouble> {
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    let (id, kept) = load(&mut tx, root(app)?, workspace, server.id, false).await?;
    let account = match kept {
        Kept::Account(account) => account,
        Kept::Key { key } => {
            let key = Zeroizing::new(key);
            if rejected != Some(&key) {
                return Ok(key);
            }
            refuse(tx, workspace, id, server).await?;
            return Err(Trouble::SignIn);
        }
    };
    drop(tx);
    if let Some(token) = account.token(rejected) {
        return Ok(token);
    }
    let turn = app.hub.renewal(id).lock_owned().await;
    let (app, server, rejected) = (app.clone(), server.clone(), rejected.cloned());
    // In a task of its own: the old token is spent as soon as the service answers, so the new one
    // is saved even when nobody waits for it any more.
    tokio::spawn(async move {
        let _turn = turn;
        renewed(&app, workspace, &server, rejected.as_ref()).await
    })
    .await
    .map_err(|_| ErrorCode::Unavailable)?
}
/// The service does not take it any more. The page asks for a new one from now on.
async fn refuse(mut tx: Tx<'_>, workspace: Id, id: Id, server: &Server) -> Result<(), ErrorCode> {
    sqlx::query("UPDATE hub_accounts SET refused=true WHERE workspace_id=$1 AND id=$2")
        .bind(workspace)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    tracing::warn!(service = server.slug, "a service ended the sign-in of Zack");
    Ok(())
}
async fn renewed(
    app: &App,
    workspace: Id,
    server: &Server,
    rejected: Option<&Zeroizing<String>>,
) -> Result<Zeroizing<String>, Trouble> {
    let root = root(app)?;
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    let (id, Kept::Account(account)) = load(&mut tx, root, workspace, server.id, true).await?
    else {
        return Err(Trouble::SignIn);
    };
    // Whoever was here before may have done it.
    if let Some(token) = account.token(rejected) {
        return Ok(token);
    }
    let way = Way::new(app);
    let client = account.client.clone();
    let fresh = timeout(RENEWAL, refresh(way.clone(), server, *account));
    let fresh = match fresh.await {
        Ok(Ok(fresh)) => fresh,
        Ok(Err(error)) => {
            let trouble = way.trouble(&error);
            if matches!(trouble, Trouble::SignIn) {
                refuse(tx, workspace, id, server).await?;
            }
            return Err(trouble);
        }
        Err(_) => return Err(Trouble::Away),
    };
    let account = Account::new(client, fresh)?;
    let envelope = sealed(root, &binding(workspace, server.id, id, ACCOUNT), &account)?;
    let epoch = envelope.epoch;
    let parts = envelope.parts();
    let mut last = save(tx, workspace, id, epoch, &parts).await;
    // The service does not take the old one again, so this one must not get lost.
    for _ in 0..2 {
        if last.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let tx = app.scoped(workspace, Id::nil()).await;
        last = match tx {
            Ok(tx) => save(tx, workspace, id, epoch, &parts).await,
            Err(code) => Err(code),
        };
    }
    last?;
    account.token(None).ok_or(Trouble::Away)
}
async fn save(
    mut tx: Tx<'_>,
    workspace: Id,
    id: Id,
    epoch: i64,
    parts: &[Vec<u8>],
) -> Result<(), ErrorCode> {
    sqlx::query("UPDATE hub_accounts SET epoch=$3,envelope=$4 WHERE workspace_id=$1 AND id=$2")
        .bind(workspace)
        .bind(id)
        .bind(epoch)
        .bind(parts)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)
}

/// A manager that has read, from the service itself, where its sign-in is. The second one is whether
/// it reads [`CLIENT`].
async fn manager(way: Arc<Way>, url: &str) -> Result<(AuthorizationManager, bool), AuthError> {
    let mut manager = AuthorizationManager::new_with_oauth_http_client(url, way).await?;
    let found = manager.resolve_metadata().await?;
    if !found.source.is_discovered() {
        // It said nothing, which can also be a bad moment. Guessed addresses get no token.
        return Err(AuthError::NoAuthorizationSupport);
    }
    let reads = &found.metadata.additional_fields;
    let reads = reads.get("client_id_metadata_document_supported") == Some(&Value::Bool(true));
    manager.set_metadata(found.metadata);
    Ok((manager, reads))
}
async fn refresh(
    way: Arc<Way>,
    server: &Server,
    account: Account,
) -> Result<StoredCredentials, AuthError> {
    let (mut manager, _) = manager(way, &server.url).await?;
    let store = InMemoryCredentialStore::new();
    store.save(account.credentials).await?;
    manager.set_credential_store(store.clone());
    manager.configure_client(account.client.config())?;
    manager.refresh_token().await?;
    store.load().await?.ok_or(AuthError::AuthorizationRequired)
}

/// Starts a sign-in and returns the page of the service where a person allows it.
pub(crate) async fn begin(app: &App, caller: &Caller, known: &Known) -> Result<String, Trouble> {
    let SignsIn::Shared(scopes) = known.signs_in else {
        return Err(ErrorCode::InvalidInput.into());
    };
    let way = Way::new(app);
    let started = timeout(
        SIGN_IN,
        start(way.clone(), &app.core.public_origin, &known.url, scopes),
    );
    let (address, begun) = started
        .await
        .map_err(|_| Trouble::Away)?
        .map_err(|error| way.trouble(&error))?;
    // The browser goes there, so it is held to the same rule.
    if !Url::parse(&address).is_ok_and(|url| plain(&url)) {
        return Err(Trouble::Barred);
    }
    let p = caller.principal;
    let digest = sha256(begun.state.csrf_token.as_bytes());
    let family = caller.family.ok_or(ErrorCode::Forbidden)?;
    let b = binding(p.workspace, p.actor, family, BEGUN);
    let envelope = sealed(root(app)?, &b, &begun)?;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query("DELETE FROM hub_sign_ins WHERE workspace_id=$1 AND expires_at<clock_timestamp()")
        .bind(p.workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    sqlx::query(
        "INSERT INTO hub_sign_ins(workspace_id,state_digest,slug,actor_id,family_id,epoch,envelope,expires_at)
         VALUES($1,$2,$3,$4,$5,$6,$7,clock_timestamp()+interval '10 minutes')",
    )
    .bind(p.workspace)
    .bind(digest.as_slice())
    .bind(&*known.slug)
    .bind(p.actor)
    .bind(family)
    .bind(envelope.epoch)
    .bind(envelope.parts())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(address)
}
async fn start(
    way: Arc<Way>,
    origin: &str,
    url: &str,
    scopes: &[&str],
) -> Result<(String, Begun), AuthError> {
    let (mut manager, reads) = manager(way, url).await?;
    let states = InMemoryStateStore::new();
    manager.set_state_store(states.clone());
    let redirect = format!("{origin}{CALLBACK}");
    // A service that reads our page needs no entry of its own for every Zack.
    let client = if reads && kind(origin) == "web" {
        Client {
            id: format!("{origin}{CLIENT}"),
            secret: None,
            redirect,
        }
    } else {
        let nobody = OAuthClientConfig::new("zack", &redirect).with_application_type(kind(origin));
        manager.configure_client(nobody)?;
        let entry = manager.register_client("Zack", &redirect, scopes).await?;
        Client {
            id: entry.client_id,
            secret: entry.client_secret,
            redirect,
        }
    };
    let mut request = AuthorizationRequest::new(&client.redirect)
        .with_scopes(scopes.iter().copied())
        .with_preregistered_client(&client.id)
        .with_application_type(kind(origin));
    if let Some(secret) = &client.secret {
        request = request.with_client_secret(secret);
    }
    let session = AuthorizationSession::new(manager, request)
        .await
        .map_err(|(_, error)| error)?;
    let lost = || AuthError::InternalError("no state in the address".into());
    let address = Url::parse(&session.auth_url)?;
    let state = address.query_pairs().find(|(name, _)| name == "state");
    let (_, state) = state.ok_or_else(lost)?;
    let state = states.load(&state).await?.ok_or_else(lost)?;
    Ok((session.auth_url, Begun { client, state }))
}

/// A sign-in that worked, and is not kept yet.
pub(crate) struct Allowed {
    pub known: Known,
    kept: Kept,
}
impl Allowed {
    /// A key that a person entered. Whether it works is asked next.
    pub fn key(known: &Known, key: &Secret) -> Result<Self, ErrorCode> {
        let key = key.expose().trim();
        let fits = (8..=4096).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic());
        Ok(Self {
            known: known.clone(),
            kept: Kept::Key {
                key: fits.then(|| key.into()).ok_or(ErrorCode::InvalidInput)?,
            },
        })
    }
}
/// The browser came back with a code. Only the person who began it, in the same browser, once.
/// Returns the service also when it did not work, so the page can say which one.
pub(crate) async fn finish(
    app: &App,
    caller: &Caller,
    state: &str,
    code: Option<&str>,
    issuer: Option<&str>,
) -> Result<Result<Allowed, (Known, Trouble)>, ErrorCode> {
    let p = caller.principal;
    let family = caller.family.ok_or(ErrorCode::Forbidden)?;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let row = sqlx::query(
        "DELETE FROM hub_sign_ins WHERE workspace_id=$1 AND state_digest=$2 AND actor_id=$3
           AND family_id=$4 AND expires_at>clock_timestamp() AND slug NOT LIKE 'google/%' RETURNING slug,epoch,envelope",
    )
    .bind(p.workspace)
    .bind(sha256(state.as_bytes()).as_slice())
    .bind(p.actor)
    .bind(family)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(ErrorCode::Expired)?;
    let b = binding(p.workspace, p.actor, family, BEGUN);
    let begun: Begun = opened(root(app)?, &b, &row)?;
    let known = match super::known(row.get("slug")) {
        Some(known) => known.clone(),
        None => servers(&mut tx, p.workspace)
            .await?
            .iter()
            .find(|server| server.slug == row.get::<&str, _>("slug"))
            .ok_or(ErrorCode::Expired)?
            .known(),
    };
    tx.commit().await.map_err(db)?;
    let Some(code) = code else {
        // The person pressed Cancel over there.
        return Ok(Err((known, Trouble::SignIn)));
    };
    let way = Way::new(app);
    let client = begun.client.clone();
    let done = timeout(
        SIGN_IN,
        exchange(way.clone(), &known.url, begun, code, issuer),
    );
    let credentials = match done.await {
        Ok(Ok(credentials)) => credentials,
        Ok(Err(error)) => return Ok(Err((known, way.trouble(&error)))),
        Err(_) => return Ok(Err((known, Trouble::Away))),
    };
    let account = Account::new(client, credentials)?;
    let kept = Kept::Account(Box::new(account));
    Ok(Ok(Allowed { known, kept }))
}
async fn exchange(
    way: Arc<Way>,
    url: &str,
    begun: Begun,
    code: &str,
    issuer: Option<&str>,
) -> Result<StoredCredentials, AuthError> {
    let (mut manager, _) = manager(way, url).await?;
    let (states, store) = (InMemoryStateStore::new(), InMemoryCredentialStore::new());
    let state = begun.state.csrf_token.clone();
    states.save(&state, begun.state).await?;
    manager.set_state_store(states);
    manager.set_credential_store(store.clone());
    manager.configure_client(begun.client.config())?;
    manager
        .exchange_code_for_token_with_issuer(code, &state, issuer)
        .await?;
    store.load().await?.ok_or(AuthError::AuthorizationRequired)
}
/// Keeps the new sign-in instead of the old one. Whoever calls this holds the lock of the workspace.
pub(crate) async fn keep(
    tx: &mut Tx<'_>,
    app: &App,
    caller: &Caller,
    server: Id,
    allowed: &Allowed,
) -> Result<(), ErrorCode> {
    let p = caller.principal;
    forget(tx, p.workspace, server).await?;
    let id = Id::new_v4();
    let b = binding(p.workspace, server, id, ACCOUNT);
    let envelope = sealed(root(app)?, &b, &allowed.kept)?;
    sqlx::query(
        "INSERT INTO hub_accounts(workspace_id,id,server_id,signed_in_by,epoch,envelope)
         VALUES($1,$2,$3,$4,$5,$6)",
    )
    .bind(p.workspace)
    .bind(id)
    .bind(server)
    .bind(p.actor)
    .bind(envelope.epoch)
    .bind(envelope.parts())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
pub(crate) async fn forget(tx: &mut Tx<'_>, workspace: Id, server: Id) -> Result<(), ErrorCode> {
    sqlx::query("DELETE FROM hub_accounts WHERE workspace_id=$1 AND server_id=$2")
        .bind(workspace)
        .bind(server)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}
/// The sign-ins of people who leave go with them.
pub(crate) async fn leave(tx: &mut Tx<'_>, workspace: Id, actors: &[Id]) -> Result<(), ErrorCode> {
    sqlx::query("DELETE FROM hub_accounts WHERE workspace_id=$1 AND signed_in_by=ANY($2)")
        .bind(workspace)
        .bind(actors)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}
/// Seals every account under the new root.
pub(crate) async fn rewrap(
    tx: &mut Tx<'_>,
    workspace: Id,
    old: &VaultRoot,
    new: &VaultRoot,
) -> Result<u64, ErrorCode> {
    let rows = sqlx::query(
        "SELECT id,server_id,epoch,envelope FROM hub_accounts
         WHERE workspace_id=$1 AND epoch=$2 FOR UPDATE",
    )
    .bind(workspace)
    .bind(old.epoch() as i64)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for row in &rows {
        let id: Id = row.get("id");
        let b = binding(workspace, row.get("server_id"), id, ACCOUNT);
        let kept: Kept = opened(old, &b, row)?;
        let envelope = sealed(new, &b, &kept)?;
        sqlx::query("UPDATE hub_accounts SET epoch=$3,envelope=$4 WHERE workspace_id=$1 AND id=$2")
            .bind(workspace)
            .bind(id)
            .bind(envelope.epoch)
            .bind(envelope.parts())
            .execute(&mut **tx)
            .await
            .map_err(db)?;
    }
    // Nobody finishes a sign-in under a root that is gone.
    sqlx::query("DELETE FROM hub_sign_ins WHERE workspace_id=$1")
        .bind(workspace)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(rows.len() as u64)
}
/// Who Zack is, for a service that reads it instead of taking an entry. Nothing in it is secret.
pub(crate) fn document(origin: &str) -> Value {
    serde_json::json!({
        "client_id": format!("{origin}{CLIENT}"),
        "client_name": "Zack",
        "client_uri": origin,
        "redirect_uris": [format!("{origin}{CALLBACK}")],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "application_type": kind(origin),
    })
}
