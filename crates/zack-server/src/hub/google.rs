//! The sign-in of people at Google, for whatever of Zack reads there. Google takes no strangers, so a
//! company makes one app there, once, and an owner or admin puts its two values in here. Then each
//! person signs in for themself. Nobody reads with the sign-in of somebody else, except what that
//! person opened to them.
//!
//! The refresh follows `OAuthAuth` of getomnico/omni (Apache-2.0), changed for this store.
use super::{
    Trouble,
    account::{ACCOUNT, RENEWAL, binding, opened, root, save, sealed},
};
use crate::{App, auth::Caller, db, keys};
use chrono::{TimeDelta, Utc};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use std::sync::Arc;
use zack_core::Tx;
use zack_proto::{ErrorCode, Id, Time};
use zeroize::Zeroizing;

/// Where Google sends the browser back to. A company enters it there.
pub(crate) const CALLBACK: &str = "/google/callback";
/// Reading Drive, with Docs and the recordings of Meet. Never more than reading.
pub(crate) const DRIVE: &str = "https://www.googleapis.com/auth/drive.readonly";
const SLUG: &str = "google";
const SIGN_IN: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const REVOKE: &str = "https://oauth2.googleapis.com/revoke";
const LARGEST: usize = 256 * 1024;

/// The app of the company at Google. It lies in the row of `hub_accounts` without a person.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Client {
    pub id: String,
    secret: String,
}
/// The sign-in of one person.
#[derive(Clone, Serialize, Deserialize)]
struct Person {
    refresh: String,
    access: String,
    until: Time,
    /// The account at Google, for the page of this person.
    mail: String,
    /// The app that it was made with. Another one cannot renew it.
    client: String,
}
/// A sign-in on its way through the browser.
#[derive(Serialize, Deserialize)]
struct Begun {
    verifier: String,
}
const BEGUN: &str = "hub sign-in";

/// The row of Google among the services. It has no tools, so `tool.find` never shows it.
async fn server(tx: &mut Tx<'_>, workspace: Id) -> Result<Option<Id>, ErrorCode> {
    sqlx::query_scalar("SELECT id FROM hub_servers WHERE workspace_id=$1 AND slug=$2")
        .bind(workspace)
        .bind(SLUG)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)
}
async fn read<T: serde::de::DeserializeOwned>(
    tx: &mut Tx<'_>,
    app: &App,
    workspace: Id,
    person: Option<Id>,
    lock: bool,
) -> Result<Option<(Id, Id, T)>, ErrorCode> {
    let Some(server) = server(tx, workspace).await? else {
        return Ok(None);
    };
    let lock = if lock { " FOR UPDATE" } else { "" };
    let row = sqlx::query(&format!(
        "SELECT id,epoch,envelope FROM hub_accounts WHERE workspace_id=$1 AND server_id=$2
           AND actor_id IS NOT DISTINCT FROM $3 AND NOT refused{lock}"
    ))
    .bind(workspace)
    .bind(server)
    .bind(person)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else { return Ok(None) };
    let id = row.get("id");
    let found = opened(root(app)?, &binding(workspace, server, id, ACCOUNT), &row)?;
    Ok(Some((server, id, found)))
}
async fn write(
    tx: &mut Tx<'_>,
    app: &App,
    caller: &Caller,
    person: Option<Id>,
    value: &impl Serialize,
) -> Result<Id, ErrorCode> {
    let p = caller.principal;
    let server: Id = sqlx::query_scalar(
        "INSERT INTO hub_servers(workspace_id,slug,name,url,account,connected_by)
         VALUES($1,$2,'Google','https://www.googleapis.com','each',$3)
         ON CONFLICT(workspace_id,slug) DO UPDATE SET name=EXCLUDED.name RETURNING id",
    )
    .bind(p.workspace)
    .bind(SLUG)
    .bind(p.actor)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    remove(tx, p.workspace, server, person).await?;
    let id = Id::new_v4();
    let envelope = sealed(
        root(app)?,
        &binding(p.workspace, server, id, ACCOUNT),
        value,
    )?;
    sqlx::query(
        "INSERT INTO hub_accounts(workspace_id,id,server_id,actor_id,signed_in_by,epoch,envelope)
         VALUES($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(p.workspace)
    .bind(id)
    .bind(server)
    .bind(person)
    .bind(p.actor)
    .bind(envelope.epoch)
    .bind(envelope.parts())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(server)
}
async fn remove(
    tx: &mut Tx<'_>,
    workspace: Id,
    server: Id,
    person: Option<Id>,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "DELETE FROM hub_accounts WHERE workspace_id=$1 AND server_id=$2 AND actor_id IS NOT DISTINCT FROM $3",
    )
    .bind(workspace)
    .bind(server)
    .bind(person)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// How far the company and this person are.
pub(crate) enum Stand {
    /// The company has no app at Google yet.
    NoApp,
    /// This person has not signed in, or Google ended it.
    SignedOut,
    /// With this account.
    In(String),
}
pub(crate) async fn stand(app: &App, workspace: Id, person: Id) -> Result<Stand, ErrorCode> {
    let mut tx = app.scoped(workspace, person).await?;
    if read::<Client>(&mut tx, app, workspace, None, false)
        .await?
        .is_none()
    {
        return Ok(Stand::NoApp);
    }
    let person = read::<Person>(&mut tx, app, workspace, Some(person), false).await?;
    Ok(person.map_or(Stand::SignedOut, |(_, _, person)| Stand::In(person.mail)))
}

/// Keeps the app of the company. Whoever calls this has checked that an owner or admin does it.
pub(crate) async fn set_client(
    tx: &mut Tx<'_>,
    app: &App,
    caller: &Caller,
    id: &str,
    secret: &str,
) -> Result<Id, ErrorCode> {
    let (id, secret) = (id.trim(), secret.trim());
    let plain =
        |text: &str| (8..=300).contains(&text.len()) && text.chars().all(|c| c.is_ascii_graphic());
    if !id.ends_with(".apps.googleusercontent.com") || !plain(id) || !plain(secret) {
        return Err(ErrorCode::InvalidInput);
    }
    let client = Client {
        id: id.into(),
        secret: secret.into(),
    };
    write(tx, app, caller, None, &client).await
}

/// Starts a sign-in and returns the page of Google.
pub(crate) async fn begin(app: &App, caller: &Caller) -> Result<String, ErrorCode> {
    let p = caller.principal;
    let family = caller.family.ok_or(ErrorCode::Forbidden)?;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let client = read::<Client>(&mut tx, app, p.workspace, None, false).await?;
    let (_, _, client) = client.ok_or(ErrorCode::NotFound)?;
    let (state, verifier) = (
        keys::b64(&keys::random::<32>()),
        keys::b64(&keys::random::<48>()),
    );
    let challenge = keys::b64(&keys::sha256(verifier.as_bytes()));
    let begun = sealed(
        root(app)?,
        &binding(p.workspace, p.actor, family, BEGUN),
        &Begun { verifier },
    )?;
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
    .bind(keys::sha256(state.as_bytes()).as_slice())
    .bind(SLUG)
    .bind(p.actor)
    .bind(family)
    .bind(begun.epoch)
    .bind(begun.parts())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let redirect = format!("{}{CALLBACK}", app.core.public_origin);
    let fields = [
        ("client_id", client.id.as_str()),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("scope", DRIVE),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        // Without these two Google gives no refresh token, or only the first time.
        ("access_type", "offline"),
        ("prompt", "consent"),
    ];
    let page = Url::parse_with_params(SIGN_IN, fields).map_err(|_| ErrorCode::Unavailable)?;
    Ok(page.into())
}
/// Why a sign-in did not work.
pub(crate) enum Refused {
    /// The person pressed Cancel, or left out the tick for Drive.
    NotAllowed,
    /// The two values of the app do not belong together, or the address of Zack is not entered.
    App,
    Away,
    Code(ErrorCode),
}
impl From<ErrorCode> for Refused {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}
/// The browser came back. Only the person who began it, in the same browser, once.
pub(crate) async fn finish(
    app: &App,
    caller: &Caller,
    state: &str,
    code: Option<&str>,
) -> Result<(), Refused> {
    let p = caller.principal;
    let family = caller.family.ok_or(ErrorCode::Forbidden)?;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let row = sqlx::query(
        "DELETE FROM hub_sign_ins WHERE workspace_id=$1 AND state_digest=$2 AND actor_id=$3 AND family_id=$4
           AND slug=$5 AND expires_at>clock_timestamp() RETURNING epoch,envelope",
    )
    .bind(p.workspace)
    .bind(keys::sha256(state.as_bytes()).as_slice())
    .bind(p.actor)
    .bind(family)
    .bind(SLUG)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(ErrorCode::Expired)?;
    let begun: Begun = opened(
        root(app)?,
        &binding(p.workspace, p.actor, family, BEGUN),
        &row,
    )?;
    let client = read::<Client>(&mut tx, app, p.workspace, None, false).await?;
    tx.commit().await.map_err(db)?;
    let code = code.ok_or(Refused::NotAllowed)?;
    let (_, _, client) = client.ok_or(Refused::App)?;
    let redirect = format!("{}{CALLBACK}", app.core.public_origin);
    let answer = ask(
        app,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", &begun.verifier),
            ("redirect_uri", &redirect),
            ("client_id", &client.id),
            ("client_secret", &client.secret),
        ],
    )
    .await
    .map_err(|trouble| match trouble {
        Trouble::SignIn => Refused::App,
        _ => Refused::Away,
    })?;
    // Google lets people take single ticks away.
    let allowed = answer["scope"].as_str().unwrap_or_default();
    let (Some(access), Some(refresh), true) = (
        answer["access_token"].as_str(),
        answer["refresh_token"].as_str(),
        allowed.split(' ').any(|scope| scope == DRIVE),
    ) else {
        return Err(Refused::NotAllowed);
    };
    let about = "https://www.googleapis.com/drive/v3/about?fields=user(emailAddress)";
    let about = app.hub.http.get(about).bearer_auth(access).send().await;
    let about: Value = match about {
        Ok(answer) if answer.status().is_success() => {
            answer.json().await.map_err(|_| Refused::Away)?
        }
        // The Drive API of the app is not switched on.
        Ok(answer) if answer.status() == 403 => return Err(Refused::App),
        _ => return Err(Refused::Away),
    };
    let person = Person {
        refresh: refresh.into(),
        access: access.into(),
        until: ends(&answer),
        mail: about["user"]["emailAddress"]
            .as_str()
            .unwrap_or("Google")
            .chars()
            .take(200)
            .collect(),
        client: client.id,
    };
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    // Somebody who is being removed right now keeps no sign-in.
    crate::oauth::lock_workspace(&mut tx, p.workspace).await?;
    zack_core::access::Viewer::load(&mut tx, p).await?;
    write(&mut tx, app, caller, Some(p.actor), &person).await?;
    tx.commit().await.map_err(db)?;
    Ok(())
}
fn ends(answer: &Value) -> Time {
    let lasts = answer["expires_in"].as_i64().unwrap_or(0).clamp(0, 86_400);
    Utc::now() + TimeDelta::seconds(lasts)
}

/// The one address that Zack sends anything to at Google. Everything else only reads.
async fn ask(app: &App, form: &[(&str, &str)]) -> Result<Value, Trouble> {
    let sent = app.hub.http.post(TOKEN).timeout(RENEWAL).form(form).send();
    let mut answer = sent.await.map_err(|_| Trouble::Away)?;
    let status = answer.status();
    let mut body = Zeroizing::new(vec![]);
    while let Some(piece) = answer.chunk().await.map_err(|_| Trouble::Away)? {
        if body.len() + piece.len() > LARGEST {
            return Err(Trouble::Away);
        }
        body.extend_from_slice(&piece);
    }
    match status.as_u16() {
        200 => serde_json::from_slice(&body).map_err(|_| Trouble::Away),
        // `invalid_grant` and `invalid_client`. Nothing but a person helps there.
        400 | 401 => Err(Trouble::SignIn),
        _ => Err(Trouble::Away),
    }
}

/// A token of this person that works now. `rejected` is one that Google refused a moment ago.
pub(crate) async fn token(
    app: &Arc<App>,
    workspace: Id,
    person: Id,
    rejected: Option<&Zeroizing<String>>,
) -> Result<Zeroizing<String>, Trouble> {
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    let found = read::<Person>(&mut tx, app, workspace, Some(person), false).await?;
    drop(tx);
    let (_, id, found) = found.ok_or(Trouble::SignIn)?;
    if let Some(token) = usable(&found, rejected) {
        return Ok(token);
    }
    let turn = app.hub.renewal(id).lock_owned().await;
    let (app, rejected) = (app.clone(), rejected.cloned());
    tokio::spawn(async move {
        let _turn = turn;
        renewed(&app, workspace, person, rejected.as_ref()).await
    })
    .await
    .map_err(|_| ErrorCode::Unavailable)?
}
/// Five minutes before its end a token counts as over.
fn usable(person: &Person, rejected: Option<&Zeroizing<String>>) -> Option<Zeroizing<String>> {
    let token = Zeroizing::new(person.access.clone());
    let fresh = person.until > Utc::now() + TimeDelta::minutes(5);
    (fresh && rejected != Some(&token)).then_some(token)
}
async fn renewed(
    app: &App,
    workspace: Id,
    person: Id,
    rejected: Option<&Zeroizing<String>>,
) -> Result<Zeroizing<String>, Trouble> {
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    let found = read::<Person>(&mut tx, app, workspace, Some(person), true).await?;
    let (server, id, mut found) = found.ok_or(Trouble::SignIn)?;
    if let Some(token) = usable(&found, rejected) {
        return Ok(token);
    }
    let client = read::<Client>(&mut tx, app, workspace, None, false).await?;
    let (_, _, client) = client.ok_or(Trouble::SignIn)?;
    let asked = match client.id == found.client {
        true => {
            let form = [
                ("grant_type", "refresh_token"),
                ("refresh_token", found.refresh.as_str()),
                ("client_id", &client.id),
                ("client_secret", &client.secret),
            ];
            ask(app, &form).await
        }
        false => Err(Trouble::SignIn),
    };
    let answer = match asked {
        Ok(answer) => answer,
        Err(Trouble::SignIn) => {
            sqlx::query("UPDATE hub_accounts SET refused=true WHERE workspace_id=$1 AND id=$2")
                .bind(workspace)
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            tx.commit().await.map_err(db)?;
            tracing::warn!("Google ended the sign-in of a person");
            return Err(Trouble::SignIn);
        }
        Err(trouble) => return Err(trouble),
    };
    let access = answer["access_token"].as_str().ok_or(Trouble::Away)?;
    found.access = access.into();
    found.until = ends(&answer);
    // Google keeps the old one, and may send a new one all the same.
    if let Some(refresh) = answer["refresh_token"].as_str() {
        found.refresh = refresh.into();
    }
    let envelope = sealed(root(app)?, &binding(workspace, server, id, ACCOUNT), &found)?;
    save(tx, workspace, id, envelope.epoch, &envelope.parts()).await?;
    Ok(Zeroizing::new(found.access))
}

/// Deletes the sign-in of this person here and tells Google that it is over.
pub(crate) async fn sign_out(app: &Arc<App>, workspace: Id, person: Id) -> Result<(), ErrorCode> {
    let mut tx = app.scoped(workspace, person).await?;
    let found = read::<Person>(&mut tx, app, workspace, Some(person), true).await?;
    if let Some(server) = server(&mut tx, workspace).await? {
        remove(&mut tx, workspace, server, Some(person)).await?;
    }
    tx.commit().await.map_err(db)?;
    if let Some((_, _, found)) = found {
        let sent = app.hub.http.post(REVOKE).timeout(RENEWAL);
        // It is gone here either way. The page says where to look at Google.
        let _ = sent.form(&[("token", found.refresh)]).send().await;
    }
    Ok(())
}
