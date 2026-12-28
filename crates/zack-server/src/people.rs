//! Who belongs to this server: its first owner, links for colleagues, roles and removal.
//!
//! None of this is an operation, so no agent, command or token reaches it. The only callers are the
//! forms in `html::people`, which take the browser session of a person. Every change locks the
//! workspace first and then asks again whether the caller still is an owner.
use crate::{
    App,
    auth::{self, Caller},
    db,
    keys::{b64, random, sha256},
    oauth, set_scope,
    sync::advance,
};
use axum::http::HeaderValue;
use serde_json::{Value, json};
use sqlx::{PgPool, Row, postgres::PgRow};
use std::time::Duration;
use zack_core::Tx;
use zack_proto::{ErrorCode, Hint, Id};

/// Any number, as long as every start of a server takes the same one.
const HOME_LOCK: i64 = 0x7A61_636B_0040;
/// A link that still works, or that this browser ($3) used within the last minute: a second press
/// of the same button counts as the first.
macro_rules! usable {
    () => {
        "i.revoked_at IS NULL AND ((i.accepted_at IS NULL AND i.expires_at>clock_timestamp())
           OR (i.accepted_at>clock_timestamp()-interval '60 seconds' AND i.browser_digest=$3))"
    };
}

/// The people of a workspace, each with the link that is open for them.
macro_rules! person_sql {
    ($rest:literal) => {
        concat!(
            "SELECT a.id,a.name,a.role,coalesce(a.verified_email,i.email) AS email,a.verified_email IS NOT NULL AS joined,
                (NOT a.enabled OR a.archived_at IS NOT NULL OR EXISTS(SELECT FROM removed_logins r
                   WHERE r.workspace_id=a.workspace_id AND lower(r.email)=lower(a.verified_email))) AS removed,
                coalesce(i.expires_at>clock_timestamp(),false) AS invited,
                (SELECT count(*) FROM actors g WHERE g.workspace_id=a.workspace_id AND g.owner_id=a.id
                   AND g.enabled AND g.archived_at IS NULL) AS agents
             FROM actors a LEFT JOIN invites i ON i.workspace_id=a.workspace_id AND i.actor_id=a.id
               AND i.accepted_at IS NULL AND i.revoked_at IS NULL
             WHERE a.workspace_id=$1 AND a.kind='human' ",
            $rest
        )
    };
}

/// Why a change of the people did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum No {
    /// The link or the person is not there, or no longer.
    Gone,
    /// The address belongs to somebody here already.
    Taken,
    LastOwner,
    Code(ErrorCode),
}
impl From<ErrorCode> for No {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}

// The server itself

/// The one workspace of this server. The first start makes it, and an import that fills another
/// one takes its place. `None` when several are in use, so nobody can tell which one is meant.
pub async fn home(pool: &PgPool) -> Result<Option<Id>, ErrorCode> {
    let mut tx = pool.begin().await.map_err(db)?;
    // Two first requests, or two processes that start together, make one workspace.
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(HOME_LOCK)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    // Whoever empties a database by hand takes this row along.
    sqlx::query("INSERT INTO installation DEFAULT VALUES ON CONFLICT DO NOTHING")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let (known, several, blind): (Option<Id>, bool, bool) = sqlx::query_as(
        "SELECT workspace_id,several,row_security_active('workspaces') FROM installation",
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    let (found, several) = if blind {
        (known, several)
    } else {
        let all: Vec<(Id, bool)> = sqlx::query_as(
            "SELECT w.id,EXISTS(SELECT FROM actors a WHERE a.workspace_id=w.id)
             FROM workspaces w ORDER BY w.created_at,w.id",
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
        let used: Vec<Id> = all.iter().filter(|w| w.1).map(|w| w.0).collect();
        match used[..] {
            [one] => (Some(one), false),
            [] => (known.or(all.first().map(|w| w.0)), false),
            _ => (None, true),
        }
    };
    if several {
        remember(&mut tx, None).await?;
        tx.commit().await.map_err(db)?;
        return Ok(None);
    }
    let id = match found {
        Some(id) => id,
        None => {
            let id = Id::new_v4();
            set_scope(&mut tx, id, Id::nil()).await?;
            sqlx::query(
                "INSERT INTO workspaces(id,slug) VALUES($1,'team-'||left($1::uuid::text,8))",
            )
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            id
        }
    };
    if known != Some(id) {
        remember(&mut tx, Some(id)).await?;
    }
    tx.commit().await.map_err(db)?;
    Ok(Some(id))
}
/// What `home` found when the server started.
pub async fn known(pool: &PgPool) -> Result<Option<Id>, sqlx::Error> {
    let row: Option<Option<Id>> = sqlx::query_scalar("SELECT workspace_id FROM installation")
        .fetch_optional(pool)
        .await?;
    Ok(row.flatten())
}
async fn remember(tx: &mut Tx<'_>, id: Option<Id>) -> Result<(), ErrorCode> {
    sqlx::query("UPDATE installation SET workspace_id=$1::uuid,several=$1::uuid IS NULL")
        .bind(id)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}

/// The link that makes the first owner, while nobody is here. It works once and for an hour, and a
/// new one ends the one before.
pub async fn start_link(
    pool: &PgPool,
    origin: &str,
    workspace: Id,
) -> Result<Option<String>, ErrorCode> {
    let mut tx = pool.begin().await.map_err(db)?;
    set_scope(&mut tx, workspace, Id::nil()).await?;
    let there: Option<Id> = sqlx::query_scalar("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(workspace)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
    if there.is_none() {
        tracing::warn!(%workspace, "ZACK_WORKSPACE_ID names no workspace. Remove it and Zack finds its own");
        return Ok(None);
    }
    if !empty(&mut tx, workspace).await? {
        return Ok(None);
    }
    sqlx::query("DELETE FROM invites WHERE workspace_id=$1 AND actor_id IS NULL")
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let token = b64(&random::<32>());
    sqlx::query(
        "INSERT INTO invites(workspace_id,lookup_digest,expires_at)
         VALUES($1,$2,clock_timestamp()+interval '1 hour')",
    )
    .bind(workspace)
    .bind(sha256(token.as_bytes()).as_slice())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(Some(format!("{origin}/start/{token}")))
}
/// A link that signs somebody in who is here already, for when no code can reach them: no mail is
/// set up, or their address is gone. Only the program on the machine of the server calls this, with
/// the login of its database. No route does. Without `who` it is for the owner.
pub async fn sign_in_link(
    pool: &PgPool,
    origin: &str,
    workspace: Id,
    who: Option<&str>,
) -> Result<String, String> {
    let fault = |_| "the database did not answer".to_owned();
    let mut tx = pool.begin().await.map_err(|error| fault(db(error)))?;
    set_scope(&mut tx, workspace, Id::nil())
        .await
        .map_err(fault)?;
    oauth::lock_workspace(&mut tx, workspace)
        .await
        .map_err(fault)?;
    let rows = sqlx::query(person_sql!("ORDER BY a.created_at,a.id"))
        .bind(workspace)
        .fetch_all(&mut *tx)
        .await
        .map_err(|error| fault(db(error)))?;
    let all: Vec<Person> = rows.iter().map(person).collect();
    if all.is_empty() {
        return Err(
            "nobody is here yet. Start the server again, it prints a link for the first owner"
                .into(),
        );
    }
    let here = |p: &&Person| p.standing == Standing::Here;
    let found: Vec<&Person> = match who.map(|who| who.trim().to_lowercase()) {
        Some(who) => all
            .iter()
            .filter(here)
            .filter(|p| p.email.as_ref().is_some_and(|e| e.to_lowercase() == who))
            .collect(),
        None => all
            .iter()
            .filter(here)
            .filter(|p| p.role == "owner")
            .collect(),
    };
    let id = match found[..] {
        [one] => one.id,
        [] => return Err("nobody who is here has this address, or there is no owner. Name the address of somebody who has joined".into()),
        _ => {
            let names: Vec<&str> = found.iter().filter_map(|p| p.email.as_deref()).collect();
            return Err(format!("there are several owners. Name one: {}", names.join(", ")));
        }
    };
    let token = b64(&random::<32>());
    new_link(&mut tx, workspace, id, None, None, &token)
        .await
        .map_err(fault)?;
    let op = "person.sign_in_link";
    record(&mut tx, workspace, id, None, op, &[id], &[], json!([]))
        .await
        .map_err(fault)?;
    tx.commit().await.map_err(|error| fault(db(error)))?;
    Ok(format!("{origin}/join/{token}"))
}
/// Whether nobody was ever here.
async fn empty(tx: &mut Tx<'_>, workspace: Id) -> Result<bool, ErrorCode> {
    sqlx::query_scalar("SELECT NOT EXISTS(SELECT FROM actors WHERE workspace_id=$1)")
        .bind(workspace)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)
}
/// Whether this server still waits for its first owner. In development the first person to sign in
/// becomes that, so it waits for nobody.
pub(crate) async fn waiting(app: &App) -> Result<bool, ErrorCode> {
    if app.core.dev_mode {
        return Ok(false);
    }
    let Some(home) = app.home().await? else {
        // With several in use there are people, only no single place to look for them.
        let several: Option<bool> = sqlx::query_scalar("SELECT several FROM installation")
            .fetch_optional(&app.core.pool)
            .await
            .map_err(db)?;
        return Ok(several != Some(true));
    };
    let mut tx = app.scoped(home, Id::nil()).await?;
    empty(&mut tx, home).await
}

// Links

pub(crate) struct Link {
    id: Id,
    workspace: Id,
    actor: Option<Id>,
    /// The link that makes the first owner.
    pub first: bool,
    /// Whoever opens it had it from the machine of the server, which is proof enough.
    pub server: bool,
    /// The address they have now, for somebody who only signs in again.
    pub address: Option<String>,
    pub name: String,
    /// Who made it.
    pub from: String,
    /// The only address that may use it.
    pub email: Option<String>,
}
fn digest(token: &str) -> Option<[u8; 32]> {
    let plain = token.len() == 43
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    plain.then(|| sha256(token.as_bytes()))
}
fn browser(app: &App, pre: &str) -> [u8; 32] {
    app.keys.mac("join", &[pre.as_bytes()])
}
/// What this link opens. Unknown, used, expired and ended ones are the same answer. Reading uses
/// nothing up, because mail scanners read.
pub(crate) async fn find(
    app: &App,
    token: &str,
    pre: Option<&str>,
) -> Result<Option<Link>, ErrorCode> {
    let Some(digest) = digest(token) else {
        return Ok(None);
    };
    let mut tx = app.at_home().await?;
    let row = sqlx::query(concat!(
        "SELECT i.id,i.workspace_id,i.actor_id,i.created_by IS NULL AS server,a.verified_email,i.email,a.name,f.name AS from_name FROM invites i
         LEFT JOIN actors a ON a.workspace_id=i.workspace_id AND a.id=i.actor_id
         LEFT JOIN actors f ON f.workspace_id=i.workspace_id AND f.id=i.created_by
         WHERE i.lookup_digest=$1 AND ($2::uuid IS NULL OR i.workspace_id=$2) AND ",
        usable!(),
        " AND CASE WHEN i.actor_id IS NULL
               THEN NOT EXISTS(SELECT FROM actors x WHERE x.workspace_id=i.workspace_id)
               ELSE a.enabled AND a.archived_at IS NULL END"
    ))
    .bind(digest.as_slice())
    .bind(app.config.workspace)
    .bind(pre.map(|pre| browser(app, pre).to_vec()))
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let text = |row: &PgRow, name| row.get::<Option<String>, _>(name).unwrap_or_default();
    let server = |row: &PgRow| row.get::<bool, _>("server");
    Ok(row.map(|row| Link {
        id: row.get("id"),
        workspace: row.get("workspace_id"),
        actor: row.get("actor_id"),
        first: row.get::<Option<Id>, _>("actor_id").is_none(),
        server: server(&row),
        address: row
            .get::<Option<String>, _>("verified_email")
            .filter(|_| server(&row)),
        name: text(&row, "name"),
        from: text(&row, "from_name"),
        email: row.get("email"),
    }))
}

/// Whether the address may belong to whom the link is for. A removed one comes back only by a link
/// that names it.
async fn free(tx: &mut Tx<'_>, link: &Link, email: &str) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT NOT EXISTS(SELECT FROM actors WHERE workspace_id=$1 AND lower(verified_email)=$2
              AND id IS DISTINCT FROM $3)
            AND ($4 OR NOT EXISTS(SELECT FROM removed_logins WHERE workspace_id=$1 AND lower(email)=$2))",
    )
    .bind(link.workspace)
    .bind(email)
    .bind(link.actor)
    .bind(link.email.as_deref() == Some(email))
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

/// Uses the link up and signs this browser in. `email` is checked by the caller.
pub(crate) async fn join(
    app: &App,
    link: &Link,
    name: &str,
    email: &str,
    pre: &str,
) -> Result<HeaderValue, No> {
    let workspace = link.workspace;
    let browser = browser(app, pre);
    if link.email.as_deref().is_some_and(|only| only != email) {
        return Err(No::Taken);
    }
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    oauth::lock_workspace(&mut tx, workspace).await?;
    // Read again now that nobody else can use it.
    let row: Option<(Option<Id>, bool)> = sqlx::query_as(concat!(
        "SELECT i.actor_id,i.accepted_at IS NOT NULL FROM invites i
         WHERE i.workspace_id=$1 AND i.id=$2 AND ",
        usable!()
    ))
    .bind(workspace)
    .bind(link.id)
    .bind(browser.as_slice())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let (actor, hint) = match row.ok_or(No::Gone)? {
        // The second of two presses. The browser dropped the answer to the first.
        (Some(actor), true) => {
            let here: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM actors WHERE workspace_id=$1 AND id=$2 AND enabled
                   AND archived_at IS NULL AND verified_email IS NOT NULL)",
            )
            .bind(workspace)
            .bind(actor)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
            if !here {
                return Err(No::Gone);
            }
            (actor, None)
        }
        (actor, _) => {
            let actor = match actor {
                Some(actor) => {
                    if !free(&mut tx, link, email).await? {
                        return Err(No::Taken);
                    }
                    sqlx::query(
                        "DELETE FROM removed_logins WHERE workspace_id=$1 AND lower(email)=$2",
                    )
                    .bind(workspace)
                    .bind(email)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
                    sqlx::query_scalar(
                        "UPDATE actors SET verified_email=$3,
                           slack_user_id=CASE WHEN lower(verified_email)=$3 THEN slack_user_id END,rev=rev+1,updated_at=clock_timestamp()
                         WHERE workspace_id=$1 AND id=$2 AND enabled AND archived_at IS NULL RETURNING id",
                    )
                    .bind(workspace)
                    .bind(actor)
                    .bind(email)
                }
                None => sqlx::query_scalar(
                    "INSERT INTO actors(workspace_id,name,handle,kind,role,verified_email)
                     SELECT $1,$2,$3,'human','owner',$4
                     WHERE NOT EXISTS (SELECT FROM actors WHERE workspace_id=$1) RETURNING id",
                )
                .bind(workspace)
                .bind(name)
                .bind(auth::handle(name))
                .bind(email),
            };
            let actor: Id = actor
                .fetch_optional(&mut *tx)
                .await
                .map_err(db)?
                .ok_or(No::Gone)?;
            sqlx::query(
                "UPDATE invites SET accepted_at=clock_timestamp(),actor_id=$3,browser_digest=$4
                 WHERE workspace_id=$1 AND id=$2",
            )
            .bind(workspace)
            .bind(link.id)
            .bind(actor)
            .bind(browser.as_slice())
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            let (op, changes) = match &link.address {
                None => ("person.join", json!([])),
                Some(old) if old.to_lowercase() == email => ("person.sign_in", json!([])),
                Some(_) => (
                    "person.sign_in",
                    json!([{ "subject": format!("actor:{actor}"), "field": "verified_email" }]),
                ),
            };
            let hint = record(&mut tx, workspace, actor, None, op, &[actor], &[], changes).await?;
            (actor, Some(hint))
        }
    };
    let cookie = auth::open_browser_session(app, &mut tx, workspace, actor).await?;
    tx.commit().await.map_err(db)?;
    if let Some(hint) = hint {
        app.core.publish_hint(hint);
    }
    tracing::info!(target: "security", %workspace, %actor, "joined");
    Ok(cookie)
}

/// Whether this server can prove by mail that an address belongs to somebody.
pub(crate) fn mails(app: &App) -> bool {
    app.config.resend_api_key.is_some() && app.config.mail_from.is_some()
}
/// Mails a code that is good for this link only.
pub(crate) async fn send_code(app: &App, link: &Link, email: &str) -> Result<Id, No> {
    app.limiter
        .hit(format!("email/{email}"), 5, Duration::from_secs(600))?;
    let (Some(key), Some(from)) = (
        app.config.resend_api_key.clone(),
        app.config.mail_from.clone(),
    ) else {
        return Err(ErrorCode::Unavailable.into());
    };
    let mut tx = app.scoped(link.workspace, Id::nil()).await?;
    if !free(&mut tx, link, email).await? {
        return Err(No::Taken);
    }
    auth::purge(&mut tx, link.workspace).await?;
    let (id, code) = (Id::new_v4(), auth::six_digits());
    sqlx::query(
        "INSERT INTO auth_challenges(workspace_id,id,kind,purpose,lookup_digest,verifier_digest,expires_at)
         VALUES($1,$2,'otp',$3,$4,$5,clock_timestamp()+interval '10 minutes')",
    )
    .bind(link.workspace)
    .bind(id)
    .bind(format!("join:{}:{email}", link.id))
    .bind(random::<32>().as_slice())
    .bind(
        app.keys
            .mac("otp", &[id.as_bytes(), code.as_bytes()])
            .as_slice(),
    )
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let (api, to) = (app.config.mail_api.clone(), email.to_owned());
    tokio::spawn(auth::send_code(api, key, from, to, code, None, id));
    Ok(id)
}
/// The address this code was mailed to, for this link. The attempt counts before it is compared.
pub(crate) async fn check_code(
    app: &App,
    link: &Link,
    challenge: Id,
    code: &str,
) -> Result<String, ErrorCode> {
    let purpose = format!("join:{}:", link.id);
    let mut tx = app.scoped(link.workspace, Id::nil()).await?;
    let row = sqlx::query(
        "UPDATE auth_challenges SET attempts=attempts+1 WHERE workspace_id=$1 AND id=$2 AND kind='otp'
         AND state='pending' AND attempts<5 AND expires_at>clock_timestamp() AND starts_with(purpose,$3)
         RETURNING purpose,verifier_digest",
    )
    .bind(link.workspace)
    .bind(challenge)
    .bind(&purpose)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(ErrorCode::Unauthenticated)?;
    tx.commit().await.map_err(db)?;
    let parts = [challenge.as_bytes().as_slice(), code.trim().as_bytes()];
    if !app.keys.verify("otp", &parts, row.get("verifier_digest")) {
        tracing::warn!(target: "security", %challenge, "wrong code for a link");
        return Err(ErrorCode::Unauthenticated);
    }
    let email = row.get::<&str, _>("purpose").strip_prefix(&purpose);
    Ok(email.ok_or(ErrorCode::Unauthenticated)?.to_owned())
}

// What an owner does

/// A transaction that holds the workspace, for somebody who is an owner while it does.
async fn as_owner(app: &App, caller: &Caller) -> Result<Tx<'static>, No> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    oauth::lock_workspace(&mut tx, p.workspace).await?;
    let still: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM connections c JOIN actors a ON a.workspace_id=c.workspace_id
           AND a.id=c.actor_id WHERE c.workspace_id=$1 AND c.id=$2 AND a.id=$3
           AND a.kind='human' AND a.role='owner' AND a.enabled AND a.archived_at IS NULL
           AND c.revoked_at IS NULL AND c.archived_at IS NULL)",
    )
    .bind(p.workspace)
    .bind(p.connection)
    .bind(p.actor)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    if !still || caller.via != auth::Via::Cookie {
        return Err(ErrorCode::Forbidden.into());
    }
    Ok(tx)
}

/// How the people of a workspace stand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Standing {
    Here,
    /// A link is out.
    Invited,
    /// Never came, and no link works.
    Waiting,
    Removed,
}
pub(crate) struct Person {
    pub id: Id,
    pub name: String,
    pub role: String,
    pub email: Option<String>,
    pub agents: i64,
    pub standing: Standing,
}
fn person(row: &PgRow) -> Person {
    let flag = |name| row.get::<bool, _>(name);
    Person {
        id: row.get("id"),
        name: row.get("name"),
        role: row.get("role"),
        email: row.get("email"),
        agents: row.get("agents"),
        standing: if flag("removed") {
            Standing::Removed
        } else if flag("joined") {
            Standing::Here
        } else if flag("invited") {
            Standing::Invited
        } else {
            Standing::Waiting
        },
    }
}
pub(crate) async fn list(app: &App, caller: &Caller) -> Result<Vec<Person>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let rows = sqlx::query(person_sql!("ORDER BY a.created_at,a.id"))
        .bind(p.workspace)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
    Ok(rows.iter().map(person).collect())
}
async fn one(tx: &mut Tx<'_>, workspace: Id, id: Id) -> Result<Person, No> {
    let row = sqlx::query(person_sql!("AND a.id=$2"))
        .bind(workspace)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    row.as_ref().map(person).ok_or(No::Gone)
}
/// One person as an owner sees them, and whether they are the only owner.
pub(crate) async fn get(app: &App, caller: &Caller, id: Id) -> Result<(Person, bool), No> {
    let mut tx = as_owner(app, caller).await?;
    let found = one(&mut tx, caller.principal.workspace, id).await?;
    let last = last_owner(&mut tx, caller.principal.workspace, &found).await?;
    Ok((found, last))
}
/// Whether nobody would be left who can change the people. Owners who never came do not count.
async fn last_owner(tx: &mut Tx<'_>, workspace: Id, who: &Person) -> Result<bool, ErrorCode> {
    if who.role != "owner" || who.standing != Standing::Here {
        return Ok(false);
    }
    let rows = sqlx::query(person_sql!("AND a.role='owner' AND a.id<>$2"))
        .bind(workspace)
        .bind(who.id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
    Ok(!rows
        .iter()
        .any(|row| person(row).standing == Standing::Here))
}

/// Stores a link for somebody and ends the one before. Without a maker it comes from the machine of
/// the server and lasts an hour.
async fn new_link(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    by: Option<Id>,
    email: Option<&str>,
    token: &str,
) -> Result<(), ErrorCode> {
    end_links(tx, workspace, "actor_id", actor).await?;
    sqlx::query(
        "INSERT INTO invites(workspace_id,actor_id,created_by,email,lookup_digest,expires_at)
         VALUES($1,$2,$3,$4,$5,clock_timestamp()
           +CASE WHEN $3::uuid IS NULL THEN interval '1 hour' ELSE interval '7 days' END)",
    )
    .bind(workspace)
    .bind(actor)
    .bind(by)
    .bind(email)
    .bind(sha256(token.as_bytes()).as_slice())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
fn url(app: &App, token: &str) -> String {
    format!("{}/join/{token}", app.core.public_origin)
}
/// Ends the open links to somebody (`actor_id`), or from somebody (`created_by`).
async fn end_links(
    tx: &mut Tx<'_>,
    workspace: Id,
    side: &'static str,
    actor: Id,
) -> Result<(), ErrorCode> {
    sqlx::query(&format!(
        "UPDATE invites SET revoked_at=clock_timestamp()
         WHERE workspace_id=$1 AND {side}=$2 AND accepted_at IS NULL AND revoked_at IS NULL"
    ))
    .bind(workspace)
    .bind(actor)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
pub(crate) fn is_role(role: &str) -> bool {
    matches!(role, "owner" | "admin" | "member")
}

/// Makes the person, so work can wait for them, and one link. `form` is the number of the page that
/// was submitted: the same page sent twice is one invitation and shows the same link again.
pub(crate) async fn invite(
    app: &App,
    caller: &Caller,
    form: Id,
    name: &str,
    role: &str,
    email: Option<&str>,
) -> Result<String, No> {
    if !is_role(role) {
        return Err(ErrorCode::InvalidInput.into());
    }
    let workspace = caller.principal.workspace;
    let mut tx = as_owner(app, caller).await?;
    let parts: [&[u8]; 5] = [
        form.as_bytes(),
        caller.principal.actor.as_bytes(),
        name.as_bytes(),
        role.as_bytes(),
        email.unwrap_or_default().as_bytes(),
    ];
    let token = b64(&app.keys.mac("invite", &parts));
    let earlier: Option<bool> = sqlx::query_scalar(
        "SELECT accepted_at IS NULL AND revoked_at IS NULL FROM invites
         WHERE workspace_id=$1 AND lookup_digest=$2",
    )
    .bind(workspace)
    .bind(sha256(token.as_bytes()).as_slice())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    match earlier {
        Some(true) => return Ok(url(app, &token)),
        Some(false) => return Err(No::Gone),
        None => {}
    }
    let mut known = None;
    if let Some(email) = email {
        let rows = sqlx::query(person_sql!(
            "AND $2 IN (lower(a.verified_email),i.email) ORDER BY a.enabled DESC"
        ))
        .bind(workspace)
        .bind(email)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
        known = rows.first().map(person);
        if known
            .as_ref()
            .is_some_and(|p| p.standing != Standing::Removed)
        {
            return Err(No::Taken);
        }
    }
    let actor = match known {
        // Somebody who was here before comes back as themselves.
        Some(before) => {
            readmit(&mut tx, workspace, before.id, Some((name, role))).await?;
            before.id
        }
        None => create(&mut tx, workspace, name, role).await?,
    };
    let by_me = Some(caller.principal.actor);
    new_link(&mut tx, workspace, actor, by_me, email, &token).await?;
    let changes = json!([{ "subject": format!("actor:{actor}"), "field": "role", "after": role }]);
    let hint = by(&mut tx, caller, "person.invite", &[actor], changes).await?;
    tx.commit().await.map_err(db)?;
    app.core.publish_hint(hint);
    Ok(url(app, &token))
}
async fn create(tx: &mut Tx<'_>, workspace: Id, name: &str, role: &str) -> Result<Id, ErrorCode> {
    let base = auth::handle(name);
    for n in 1..1000 {
        let handle = if n == 1 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let made = sqlx::query_scalar(
            "INSERT INTO actors(workspace_id,name,handle,kind,role) VALUES($1,$2,$3,'human',$4)
             ON CONFLICT (workspace_id,handle) DO NOTHING RETURNING id",
        )
        .bind(workspace)
        .bind(name)
        .bind(handle)
        .bind(role)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if let Some(id) = made {
            return Ok(id);
        }
    }
    Err(ErrorCode::Unavailable)
}
/// Back on the list, but not signed in. The address and Slack count again once the new link is used,
/// or a button in an old Slack message would answer for them before that.
async fn readmit(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    renamed: Option<(&str, &str)>,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE actors SET enabled=true,archived_at=NULL,verified_email=NULL,slack_user_id=NULL,name=coalesce($3,name),
           role=coalesce($4,'member'),rev=rev+1,updated_at=clock_timestamp() WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace)
    .bind(actor)
    .bind(renamed.map(|r| r.0))
    .bind(renamed.map(|r| r.1))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
/// A new link for somebody who has not joined, or who was removed. The address they had stays
/// theirs: only it can use the link.
pub(crate) async fn relink(app: &App, caller: &Caller, id: Id) -> Result<(Person, String), No> {
    let workspace = caller.principal.workspace;
    let mut tx = as_owner(app, caller).await?;
    let mut who = one(&mut tx, workspace, id).await?;
    match who.standing {
        Standing::Here => return Err(No::Taken),
        Standing::Removed => {
            readmit(&mut tx, workspace, id, None).await?;
            who.role = "member".into();
        }
        Standing::Invited | Standing::Waiting => {}
    }
    let token = b64(&random::<32>());
    let by_me = Some(caller.principal.actor);
    new_link(&mut tx, workspace, id, by_me, who.email.as_deref(), &token).await?;
    let hint = by(&mut tx, caller, "person.invite", &[id], json!([])).await?;
    tx.commit().await.map_err(db)?;
    app.core.publish_hint(hint);
    Ok((who, url(app, &token)))
}

pub(crate) async fn set_role(app: &App, caller: &Caller, id: Id, role: &str) -> Result<(), No> {
    if !is_role(role) {
        return Err(ErrorCode::InvalidInput.into());
    }
    let workspace = caller.principal.workspace;
    let mut tx = as_owner(app, caller).await?;
    let who = one(&mut tx, workspace, id).await?;
    if who.standing == Standing::Removed {
        return Err(No::Gone);
    }
    if who.role == role {
        return Ok(());
    }
    if last_owner(&mut tx, workspace, &who).await? {
        return Err(No::LastOwner);
    }
    sqlx::query(
        "UPDATE actors SET role=$3,rev=rev+1,updated_at=clock_timestamp() WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace)
    .bind(id)
    .bind(role)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    if who.role == "owner" {
        // Or a link made just before would be a way back up.
        end_links(&mut tx, workspace, "created_by", id).await?;
        if who.standing == Standing::Here {
            end_links(&mut tx, workspace, "actor_id", id).await?;
        }
    }
    let subject = format!("actor:{id}");
    let changes =
        json!([{ "subject": subject, "field": "role", "before": who.role, "after": role }]);
    let hint = by(&mut tx, caller, "person.role", &[id], changes).await?;
    tx.commit().await.map_err(db)?;
    app.core.publish_hint(hint);
    Ok(())
}

/// Ends everything this person and their agents hold. What they wrote stays, under their name.
pub(crate) async fn remove(app: &App, caller: &Caller, id: Id) -> Result<(), No> {
    let workspace = caller.principal.workspace;
    let mut tx = as_owner(app, caller).await?;
    let who = one(&mut tx, workspace, id).await?;
    if who.standing == Standing::Removed {
        return Ok(());
    }
    if last_owner(&mut tx, workspace, &who).await? {
        return Err(No::LastOwner);
    }
    let gone: Vec<Id> = sqlx::query_scalar(
        "UPDATE actors SET enabled=false,rev=rev+1,updated_at=clock_timestamp()
         WHERE workspace_id=$1 AND (id=$2 OR owner_id=$2) AND enabled RETURNING id",
    )
    .bind(workspace)
    .bind(id)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let mut all = gone.clone();
    if !all.contains(&id) {
        all.push(id);
    }
    // Links to them, and those they handed out: one of these could be a way back in.
    end_links(&mut tx, workspace, "actor_id", id).await?;
    end_links(&mut tx, workspace, "created_by", id).await?;
    for sql in [
        "UPDATE api_tokens SET revoked_at=clock_timestamp()
         WHERE workspace_id=$1 AND actor_id=ANY($2) AND revoked_at IS NULL",
        "UPDATE auth_challenges SET state='expired'
         WHERE workspace_id=$1 AND actor_id=ANY($2) AND state IN ('pending','authorized')",
    ] {
        sqlx::query(sql)
            .bind(workspace)
            .bind(&all)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    let open: Vec<(Id, Option<Id>)> = sqlx::query_as(
        "SELECT c.id,f.id FROM connections c LEFT JOIN token_families f
           ON f.workspace_id=c.workspace_id AND f.connection_id=c.id
         WHERE c.workspace_id=$1 AND c.actor_id=ANY($2) AND c.revoked_at IS NULL",
    )
    .bind(workspace)
    .bind(&all)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    for (connection, family) in &open {
        let family = family.unwrap_or_default();
        oauth::end_connection(&mut tx, workspace, family, *connection).await?;
    }
    let mut touched = hand_over_keys(&mut tx, workspace, id, &all, caller.principal.actor).await?;
    if !touched.is_empty() {
        // Others see a different set of keys now, as after any change of who may see a collection.
        zack_core::sync::bump_epoch(&mut tx, workspace).await?;
    }
    touched.extend(withdraw(&mut tx, workspace, &all).await?);
    let subject = format!("actor:{id}");
    let changes =
        json!([{ "subject": subject, "field": "enabled", "before": true, "after": false }]);
    let p = caller.principal;
    let hint = record(
        &mut tx,
        workspace,
        p.actor,
        // Whoever removes themselves has just ended this connection.
        Some(p.connection),
        "person.remove",
        &all,
        &touched,
        changes,
    )
    .await?;
    tx.commit().await.map_err(db)?;
    for (connection, _) in open {
        app.forget(connection);
    }
    app.core.publish_hint(hint);
    tracing::info!(target: "security", %workspace, actor = %id, by = %p.actor, "removed");
    Ok(())
}
/// Takes them out of every key collection. One that others use goes to whoever removes them, so it
/// still has somebody who can change it. One that only they could see stays closed.
async fn hand_over_keys(
    tx: &mut Tx<'_>,
    workspace: Id,
    who: Id,
    all: &[Id],
    heir: Id,
) -> Result<Vec<(&'static str, Id, i64)>, ErrorCode> {
    let rows: Vec<(Id, i64)> = sqlx::query_as(
        "WITH without AS (
           SELECT c.id,c.owner_id,
             ARRAY(SELECT m FROM unnest(c.visible_to) m WHERE m<>ALL($2)) AS visible_to,
             ARRAY(SELECT m FROM unnest(c.writers) m WHERE m<>ALL($2)) AS writers,
             ARRAY(SELECT m FROM unnest(c.approvers) m WHERE m<>ALL($2)) AS approvers
           FROM key_collections c WHERE c.workspace_id=$1 AND c.archived_at IS NULL
             AND (c.owner_id=$3 OR c.visible_to&&$2 OR c.writers&&$2 OR c.approvers&&$2))
         UPDATE key_collections c SET visible_to=w.visible_to,writers=w.writers,approvers=w.approvers,
           owner_id=CASE WHEN w.owner_id=$3 AND $4<>$3 AND EXISTS(SELECT FROM actors a WHERE a.workspace_id=$1
             AND a.id=ANY(w.visible_to||w.writers||w.approvers) AND a.enabled AND a.archived_at IS NULL)
             THEN $4 ELSE w.owner_id END,
           rev=c.rev+1,updated_at=clock_timestamp()
         FROM without w WHERE c.workspace_id=$1 AND c.id=w.id RETURNING c.id,c.rev",
    )
    .bind(workspace)
    .bind(all)
    .bind(who)
    .bind(heir)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(rows
        .into_iter()
        .map(|(id, rev)| ("key_collection", id, rev))
        .collect())
}
/// What they or their agents asked for and nobody has answered. Nobody would hear the answer.
async fn withdraw(
    tx: &mut Tx<'_>,
    workspace: Id,
    all: &[Id],
) -> Result<Vec<(&'static str, Id, i64)>, ErrorCode> {
    let rows: Vec<(Id, i64)> = sqlx::query_as(
        "UPDATE requests SET state='withdrawn',rev=rev+1,updated_at=clock_timestamp()
         WHERE workspace_id=$1 AND requester_id=ANY($2)
           AND state IN ('pending','open','pending_release','fallback') RETURNING id,rev",
    )
    .bind(workspace)
    .bind(all)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let ids: Vec<Id> = rows.iter().map(|r| r.0).collect();
    // The revision of a key request stays in lockstep with its batch.
    sqlx::query(
        "UPDATE key_batches SET state='revoked',rev=rev+1,updated_at=clock_timestamp()
         WHERE workspace_id=$1 AND id=ANY($2) AND state='pending'",
    )
    .bind(workspace)
    .bind(ids)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(rows
        .into_iter()
        .map(|(id, rev)| ("request", id, rev))
        .collect())
}

async fn by(
    tx: &mut Tx<'_>,
    caller: &Caller,
    op: &str,
    actors: &[Id],
    changes: Value,
) -> Result<Hint, ErrorCode> {
    let p = caller.principal;
    record(
        tx,
        p.workspace,
        p.actor,
        Some(p.connection),
        op,
        actors,
        &[],
        changes,
    )
    .await
}
/// One audited, sequenced change. Every client learns of it, so open streams check again.
#[expect(clippy::too_many_arguments)]
async fn record(
    tx: &mut Tx<'_>,
    workspace: Id,
    author: Id,
    connection: Option<Id>,
    op: &str,
    actors: &[Id],
    more: &[(&str, Id, i64)],
    changes: Value,
) -> Result<Hint, ErrorCode> {
    let event = Id::new_v4();
    let rows: Vec<(Id, i64)> =
        sqlx::query_as("SELECT id,rev FROM actors WHERE workspace_id=$1 AND id=ANY($2)")
            .bind(workspace)
            .bind(actors)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
    let mut touched: Vec<_> = rows.iter().map(|(id, rev)| ("actor", *id, *rev)).collect();
    touched.extend_from_slice(more);
    let hint = advance(tx, workspace, &touched, Some(event)).await?;
    let subjects: Vec<String> = actors.iter().map(|id| format!("actor:{id}")).collect();
    sqlx::query(
        "INSERT INTO audit_events(workspace_id,id,actor_id,connection_id,sync_seq,op,subjects,safe_changes)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(workspace)
    .bind(event)
    .bind(author)
    .bind(connection)
    .bind(hint.through.get())
    .bind(op)
    .bind(&subjects)
    .bind(changes)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(hint)
}
