//! Notifications on a phone and its watch: when something new waits for a decision. A device
//! remembers what waited when it was last looked at, so there is no queue, and what somebody
//! decided in the meantime makes nothing ring.
use super::{home::*, *};
use crate::webpush::{Address, Failure, Identity};
use sqlx::postgres::PgRow;
use std::time::Duration;
use tokio::sync::watch;
use zack_core::{Principal, auth::signed_in_sql};
use zeroize::Zeroizing;

const PATH: &str = "/notifications";
const SCRIPT: &str = include_str!("push.js");
static WITH_SCRIPT: LazyLock<HeaderValue> = LazyLock::new(|| {
    let hash = STANDARD.encode(sha256(SCRIPT.as_bytes()));
    let policy = POLICY.to_str().expect("policy characters");
    format!("{policy}; worker-src 'self'; script-src 'sha256-{hash}'")
        .parse()
        .expect("policy characters")
});

pub(super) fn routes() -> Router<Arc<App>> {
    let headers = [
        (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
        (header::CACHE_CONTROL, "no-cache"),
    ];
    Router::new()
        .route(PATH, routing::get(show).post(switch))
        .route(
            "/sw.js",
            routing::get(async move || (headers, include_str!("sw.js"))),
        )
}

/// The key pair of this workspace. The first look at the page makes it.
async fn identity(app: &App, workspace: Id) -> Result<Identity, ErrorCode> {
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    let bound = [workspace.as_bytes().as_slice()];
    let stored: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT push_key FROM workspaces WHERE id=$1 FOR UPDATE")
            .bind(workspace)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
    let known = stored.as_deref().and_then(|sealed| {
        let plain = Zeroizing::new(app.keys.open("push", &bound, sealed)?);
        Identity::open(&plain)
    });
    if let Some(known) = known {
        return Ok(known);
    }
    let plain = Zeroizing::new(Identity::fresh());
    // Browsers take nothing from a sender they did not subscribe to.
    sqlx::query(
        "WITH old AS (DELETE FROM push_devices WHERE workspace_id=$1)
         UPDATE workspaces SET push_key=$2 WHERE id=$1",
    )
    .bind(workspace)
    .bind(app.keys.seal("push", &bound, &plain))
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Identity::open(&plain).ok_or(ErrorCode::Unavailable)
}

// The page

async fn show(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            Some(caller) => settings(&app, &caller, 200, None).await,
            None => Ok(front(PATH).show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn settings(
    app: &App,
    caller: &Caller,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let public = identity(app, p.workspace).await?.public();
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let on: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM push_devices WHERE workspace_id=$1 AND connection_id=$2)",
    )
    .bind(p.workspace)
    .bind(p.connection)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    let form = format!(
        "action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">",
        csrf(app, &holder(caller), PATH)
    );
    let switch = if on {
        format!(
            "<p class=\"ok\" role=\"status\">{w0}</p><form method=\"post\" {form}<button name=\"action\" value=\"off\">{w1}</button></form>",
            w0 = t!("push.on_for_this_device"),
            w1 = t!("push.turn_off")
        )
    } else {
        format!(
            "<p id=\"why\" role=\"status\">{w0}</p><form method=\"post\" hidden data-push=\"{public}\" {form}<input type=\"hidden\" name=\"action\" value=\"on\"><input type=\"hidden\" name=\"endpoint\"><input type=\"hidden\" name=\"key\"><input type=\"hidden\" name=\"secret\"><button class=\"p\">{w1}</button></form><script data-home=\"{w2}\" data-cannot=\"{w3}\" data-blocked=\"{w4}\" data-failed=\"{w5}\">{SCRIPT}</script>",
            w0 = t!("push.this_needs_javascript"),
            w1 = t!("push.turn_on"),
            w2 = t!("push.home_screen"),
            w3 = t!("push.cannot"),
            w4 = t!("push.blocked"),
            w5 = t!("push.failed")
        )
    };
    let main = format!(
        "<article class=\"card\">{}<h1>{w0}</h1><p>{w1}</p>{switch}</article>",
        note(message),
        w0 = t!("home.notifications"),
        w1 = t!("push.when_something_waits_for_your")
    );
    let mut page = phone::shell(status, t!("home.notifications"), "", 0, &main);
    page.headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, WITH_SCRIPT.clone());
    Ok(page)
}
async fn switch(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(front(PATH).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            let text = t!("push.this_page_was_open_too");
            return settings(&app, &caller, 403, Some(text)).await;
        }
        let p = caller.principal;
        let trouble = if form.action == "on" {
            on(&app, p, &form).await?
        } else {
            let mut tx = app.scoped(p.workspace, p.actor).await?;
            forget(&mut tx, p, "").await?;
            tx.commit().await.map_err(db)?;
            None
        };
        match trouble {
            None => Ok(redirect(PATH)),
            Some(text) => settings(&app, &caller, 400, Some(text)).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
/// This sign-in, and the same browser under another one.
async fn forget(tx: &mut Tx<'_>, p: Principal, endpoint: &str) -> Result<(), ErrorCode> {
    sqlx::query(
        "DELETE FROM push_devices WHERE workspace_id=$1 AND (connection_id=$2 OR endpoint=$3)",
    )
    .bind(p.workspace)
    .bind(p.connection)
    .bind(endpoint)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
/// The first message proves that the way is open while somebody looks. Without it nothing is on.
async fn on(app: &App, p: Principal, form: &Form) -> Result<Option<&'static str>, ErrorCode> {
    let bytes = |text: &str| crate::keys::unb64(text).unwrap_or_default();
    let address = Address {
        endpoint: form.endpoint.clone(),
        key: bytes(&form.key),
        secret: bytes(&form.secret),
    };
    if !address.usable() {
        return Ok(Some(t!("push.zack_does_not_know_how")));
    }
    let tries = format!("push {}", p.actor);
    if app.limiter.hit(tries, 1, Duration::from_secs(10)).is_err() {
        return Ok(Some(t!("push.wait_ten_seconds_then_try")));
    }
    let who = identity(app, p.workspace).await?;
    let hello = (
        t!("push.notifications_are_on"),
        t!("push.zack_rings_here_when_it"),
    );
    if send(app, &who, &address, hello, PATH).await.is_err() {
        return Ok(Some(t!("push.the_first_message_did_not")));
    }
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    forget(&mut tx, p, &address.endpoint).await?;
    let (_, told) = waiting(&mut tx, p).await?;
    sqlx::query(
        "INSERT INTO push_devices(workspace_id,actor_id,connection_id,endpoint,public_key,secret,told)
         VALUES($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(p.connection)
    .bind(&address.endpoint)
    .bind(&address.key)
    .bind(&address.secret)
    .bind(told)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    sqlx::query(
        "UPDATE actors SET digest_language=coalesce(digest_language,$3) WHERE workspace_id=$1 AND id=$2",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(zack_i18n::tag())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(None)
}

// Messages

/// What waits for this person now, and the sorted ids of it.
async fn waiting(tx: &mut Tx<'_>, p: Principal) -> Result<(Vec<PgRow>, Vec<Id>), ErrorCode> {
    let viewer = Viewer::load(tx, p).await?;
    let rows = needs(tx, &viewer, 200).await?;
    let mut ids: Vec<Id> = rows.iter().map(|row| row.get("id")).collect();
    ids.sort_unstable();
    Ok((rows, ids))
}
async fn send(
    app: &App,
    who: &Identity,
    to: &Address,
    (title, body): (&str, &str),
    path: &str,
) -> Result<(), Failure> {
    let origin = &app.core.public_origin;
    // iPhones show this by themselves, every other browser through `/sw.js`.
    let message = serde_json::json!({ "web_push": 8030, "notification": {
        "title": title, "body": body, "navigate": format!("{origin}{path}"), "tag": "inbox",
    }});
    app.push.send(who, origin, to, &message.to_string()).await
}

/// Until the server stops. Looks when anything was written, and otherwise once a minute.
pub(crate) async fn run(app: Arc<App>, mut stop: watch::Receiver<bool>) {
    let (mut seen, mut idle) = (0, 0);
    while !*stop.borrow() {
        let round = async {
            let Some(workspace) = app.home().await? else {
                return Ok(seen);
            };
            let mut tx = app.scoped(workspace, Id::nil()).await?;
            let now = sqlx::query_scalar("SELECT sync_seq FROM workspaces WHERE id=$1")
                .bind(workspace)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
            drop(tx);
            if now != seen || idle >= 20 {
                idle = 0;
                tick(&app, workspace).await?;
            }
            Ok::<i64, ErrorCode>(now)
        };
        match round.await {
            Ok(now) => seen = now,
            Err(_) => tracing::warn!("notifications are waiting, trying again"),
        }
        idle += 1;
        tokio::select! {
            _ = stop.changed() => return,
            () = tokio::time::sleep(Duration::from_secs(3)) => {}
        }
    }
}
/// Looks once at every device that may ring again.
async fn tick(app: &App, workspace: Id) -> Result<(), ErrorCode> {
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    sqlx::query(&format!(
        "DELETE FROM push_devices d USING connections c WHERE d.workspace_id=$1 AND c.workspace_id=$1
         AND c.id=d.connection_id AND NOT {}",
        signed_in_sql("c")
    ))
    .bind(workspace)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    let devices = sqlx::query("SELECT * FROM push_devices WHERE workspace_id=$1 AND due_at<=now()")
        .bind(workspace)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    for device in &devices {
        ring(app, workspace, device).await?;
    }
    Ok(())
}
async fn ring(app: &App, workspace: Id, device: &PgRow) -> Result<(), ErrorCode> {
    let p = Principal {
        workspace,
        actor: device.get("actor_id"),
        connection: device.get("connection_id"),
        private: false,
    };
    let to = Address {
        endpoint: device.get("endpoint"),
        key: device.get("public_key"),
        secret: device.get("secret"),
    };
    let mut tx = app.scoped(workspace, p.actor).await?;
    // Nobody asks for this message, so it speaks like the page or the window that switched it on.
    let language: Option<String> =
        sqlx::query_scalar("SELECT digest_language FROM actors WHERE workspace_id=$1 AND id=$2")
            .bind(workspace)
            .bind(p.actor)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
    let (rows, ids) = waiting(&mut tx, p).await?;
    let told: Vec<Id> = device.get("told");
    if ids == told {
        return Ok(());
    }
    let mut fresh = rows.iter().filter(|row| !told.contains(&row.get("id")));
    let (first, more) = (fresh.next(), fresh.next().is_some());
    // Writes down what was told. Two servers never tell the same, and a pause of two minutes
    // turns what comes meanwhile into one message.
    let set = async |tx: &mut Tx<'_>, new: &[Id], old: &[Id], wait: i64| {
        sqlx::query(
            "UPDATE push_devices SET told=$4,due_at=now()+make_interval(secs=>$6)
             WHERE workspace_id=$1 AND connection_id=$2 AND endpoint=$3 AND told=$5",
        )
        .bind(workspace)
        .bind(p.connection)
        .bind(&to.endpoint)
        .bind(new)
        .bind(old)
        .bind(wait as f64)
        .execute(&mut **tx)
        .await
        .map_err(db)
        .map(|done| done.rows_affected() == 1)
    };
    let pause = if first.is_some() { 120 } else { 0 };
    let mine = set(&mut tx, &ids, &told, pause).await?;
    tx.commit().await.map_err(db)?;
    let Some(first) = first.filter(|_| mine) else {
        return Ok(());
    };
    // Who and how many, and never what about: anybody can read a lock screen.
    let count = rows.len();
    let says = async {
        if more {
            let title = t!("push.decisions_wait_for_you", count = count);
            return (title, String::new(), "/".into());
        }
        let mut body = chip(first.get("kind")).to_owned();
        if count > 1 {
            let _ = write!(body, "{}", t!("push.waiting", count = count));
        }
        let name = short(&crate::spelled(first.get("requester")), 80);
        (t!("push.needs_you", name = name), body, place(first))
    };
    let (title, body, path) = crate::lang::follow(language.as_deref(), says).await;
    let who = identity(app, workspace).await?;
    let sent = send(app, &who, &to, (&title, &body), &path).await;
    let mut tx = app.scoped(workspace, p.actor).await?;
    match sent {
        Ok(()) => return Ok(()),
        Err(Failure::Gone) => forget(&mut tx, p, &to.endpoint).await?,
        Err(Failure::Later(wait)) => {
            set(&mut tx, &told, &ids, wait.max(30)).await?;
        }
    }
    tx.commit().await.map_err(db)
}

#[cfg(test)]
#[path = "push_tests.rs"]
mod tests;
