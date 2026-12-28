//! Notifications on a phone, for one browser at a time and only after somebody switched them on.
//!
//! There is no second queue. A device remembers how far the log was read for it, and what is
//! still true when its turn comes is what it hears about: a question that was answered in the
//! meantime is not announced. iPhones show the message without any script of ours, every
//! other browser shows it through `/sw.js`.
use super::{home::*, lists::*, *};
use crate::webpush::{Address, Failure, Identity};
use sqlx::postgres::PgRow;
use std::time::Duration;
use tokio::sync::watch;
use zack_core::{Principal, auth::signed_in_sql};
use zeroize::Zeroizing;

const PATH: &str = "/notifications";
/// After a message a device is left alone for this long. What comes meanwhile is one message.
const PAUSE: &str = "interval '2 minutes'";
/// Somebody who presses the button again and again gets one test in this time.
const TEST_PAUSE: Duration = Duration::from_secs(10);

pub(super) fn routes() -> Router<Arc<App>> {
    let worker = async || {
        (
            [
                (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            include_str!("sw.js"),
        )
    };
    Router::new()
        .route(PATH, routing::get(show).post(switch))
        .route("/sw.js", routing::get(worker))
}

struct Device {
    id: Id,
    who: Principal,
    address: Address,
    attempts: i32,
}
impl Device {
    fn of(row: &PgRow) -> Self {
        Self {
            id: row.get("id"),
            who: Principal {
                workspace: row.get("workspace_id"),
                actor: row.get("actor_id"),
                connection: row.get("connection_id"),
                private: false,
            },
            address: Address {
                endpoint: row.get("endpoint"),
                key: row.get("public_key"),
                secret: row.get("secret"),
            },
            attempts: row.get("attempts"),
        }
    }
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
    sqlx::query("UPDATE workspaces SET push_key=$2 WHERE id=$1")
        .bind(workspace)
        .bind(app.keys.seal("push", &bound, &plain))
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    // Browsers take nothing from a sender they did not subscribe to.
    sqlx::query("DELETE FROM push_devices WHERE workspace_id=$1")
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Identity::open(&plain).ok_or(ErrorCode::Unavailable)
}

// The page

const HELP: [(&str, &str); 4] = [
    (
        "home",
        "On an iPhone or iPad, notifications need Zack on the Home Screen. In Safari, tap Share, then Add to Home Screen. Open Zack from there and come back to this page.",
    ),
    (
        "blocked",
        "Notifications from Zack are blocked on this device. Allow them in its settings, then open this page again.",
    ),
    ("none", "This browser cannot receive notifications."),
    (
        "failed",
        "The browser did not switch notifications on. Check your connection and try again.",
    ),
];

async fn show(State(app): AppRef, request: Request) -> Response {
    signed(&app, request, PATH, async |caller, _| {
        settings(&app, &caller, 200, None).await
    })
    .await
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
    let devices = sqlx::query(
        "SELECT id,connection_id=$3 AS here,failed_at IS NOT NULL AS failed,to_char(created_at,'YYYY-MM-DD') AS since
         FROM push_devices WHERE workspace_id=$1 AND actor_id=$2 ORDER BY created_at DESC,id LIMIT 20",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(p.connection)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let quiet: Option<(String, String, String)> = sqlx::query_as(
        "SELECT to_char(slack_start,'HH24:MI'),to_char(slack_end,'HH24:MI'),slack_zone FROM actors
         WHERE workspace_id=$1 AND id=$2 AND slack_start<>slack_end",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    drop(tx);
    let token = csrf(app, &holder(caller), PATH);
    let form = format!(
        "<form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">"
    );
    let mut main = String::from("<article class=\"card\"><h1>Notifications</h1>");
    if let Some(text) = message {
        let _ = write!(main, "<p class=\"note\" role=\"alert\">{text}</p>");
    }
    main.push_str("<p>Zack tells this device when somebody waits for your decision, when your question is answered and when a person gives you an issue. Private work is announced without its title.</p>");
    match devices.iter().find(|d| d.get("here")) {
        Some(device) => {
            main.push_str(if device.get("failed") {
                "<p class=\"note\" role=\"status\">The last message did not arrive. Turn notifications off and on again.</p>"
            } else {
                "<p class=\"ok\" role=\"status\">On for this device</p>"
            });
            let _ = write!(
                main,
                "{form}<button name=\"action\" value=\"test\">Send a test</button><button class=\"q\" name=\"action\" value=\"off\">Turn off</button></form>"
            );
        }
        None => {
            let _ = write!(
                main,
                "<form method=\"post\" action=\"{PATH}\" data-push=\"{public}\" hidden><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"action\" value=\"on\"><input type=\"hidden\" name=\"endpoint\"><input type=\"hidden\" name=\"key\"><input type=\"hidden\" name=\"secret\"><button class=\"p\">Turn on</button></form>"
            );
            for (when, text) in HELP {
                let _ = write!(
                    main,
                    "<p class=\"note\" role=\"status\" data-when=\"{when}\" hidden>{text}</p>"
                );
            }
            main.push_str("<noscript><p class=\"note\">Turning this on needs JavaScript, because only the browser can ask you for permission.</p></noscript>");
        }
    }
    if let Some((start, end, zone)) = quiet {
        let _ = write!(
            main,
            "<p class=\"fine\">Your quiet hours from {start} until {end} ({}) apply here too. <a href=\"/slack\">Change them</a></p>",
            fit(&zone, 60)
        );
    }
    main.push_str("</article>");
    let others: Vec<_> = devices
        .iter()
        .filter(|d| !d.get::<bool, _>("here"))
        .collect();
    if !others.is_empty() {
        main.push_str("<section class=\"card\"><h2>Your other devices</h2>");
        for device in others {
            let since: &str = device.get("since");
            let _ = write!(
                main,
                "{form}<input type=\"hidden\" name=\"id\" value=\"{}\"><p>On since {since}</p><button name=\"action\" value=\"off\" aria-label=\"Turn off the device that is on since {since}\">Turn off</button></form>",
                device.get::<Id, _>("id")
            );
        }
        main.push_str("</section>");
    }
    main.push_str(BACK);
    Ok(shell(status, "Notifications", Tab::Inbox, &main))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Switch {
    csrf: String,
    action: String,
    id: String,
    endpoint: String,
    key: String,
    secret: String,
}
async fn switch(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, body) = posted(&app, request).await?;
        let entry: Result<Form, _> = fields(&parts.headers, &body).await;
        let form: Result<Switch, _> = fields(&parts.headers, &body).await;
        // The address of a browser and its secret are nobody else's business.
        api::clear(body);
        let (entry, form) = (entry?, form?);
        let Some(caller) = person(&app, &parts).await? else {
            if matches!(entry.action.as_str(), "email" | "verify" | "restart") {
                return Ok(front(PATH).post(&app, &parts, &entry).await);
            }
            let text = "You were signed out and nothing was changed.";
            return Ok(front(PATH).show(&app, &parts, 401, Some(text)));
        };
        super::settle(&app, &caller).await;
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            let text = "This page was open too long. Try again.";
            return settings(&app, &caller, 403, Some(text)).await;
        }
        let trouble = match form.action.as_str() {
            "on" => on(&app, &caller, &form).await?,
            "test" => hello(&app, &caller).await?,
            "off" => {
                off(&app, &caller, form.id.parse().ok()).await?;
                None
            }
            _ => return Err(ErrorCode::InvalidInput),
        };
        match trouble {
            None => Ok(redirect(PATH)),
            Some((status, text)) => settings(&app, &caller, status, Some(text)).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
/// What a page has to say after a button was pressed, with its status.
type Trouble = Option<(u16, &'static str)>;
async fn on(app: &App, caller: &Caller, form: &Switch) -> Result<Trouble, ErrorCode> {
    let bytes = |text: &str| crate::keys::unb64(text).unwrap_or_default();
    let address = Address {
        endpoint: form.endpoint.clone(),
        key: bytes(&form.key),
        secret: bytes(&form.secret),
    };
    if !address.usable() {
        return Ok(Some((400, "Zack does not know how to reach this browser.")));
    }
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    // The same browser under another name, or this session with an older address.
    sqlx::query(
        "DELETE FROM push_devices WHERE workspace_id=$1 AND (connection_id=$2 OR endpoint=$3)",
    )
    .bind(p.workspace)
    .bind(p.connection)
    .bind(&address.endpoint)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    sqlx::query(
        "INSERT INTO push_devices(workspace_id,actor_id,connection_id,endpoint,public_key,secret,seen)
         SELECT id,$2,$3,$4,$5,$6,sync_seq FROM workspaces WHERE id=$1",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(p.connection)
    .bind(&address.endpoint)
    .bind(&address.key)
    .bind(&address.secret)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(hello(app, caller)
        .await?
        .map(|(status, text)| match status {
            429 => (200, "On again. You can send a test in a few seconds."),
            _ => (status, text),
        }))
}
async fn off(app: &App, caller: &Caller, device: Option<Id>) -> Result<(), ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query(
        "DELETE FROM push_devices WHERE workspace_id=$1 AND actor_id=$2
         AND CASE WHEN $4::uuid IS NULL THEN connection_id=$3 ELSE id=$4 END",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(p.connection)
    .bind(device)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)
}
/// The first message proves that the way is open, or says what is wrong while somebody looks.
async fn hello(app: &App, caller: &Caller) -> Result<Trouble, ErrorCode> {
    let p = caller.principal;
    let key = format!("push test {}", p.connection);
    if app.limiter.hit(key, 1, TEST_PAUSE).is_err() {
        let text = "One test every ten seconds. Wait a moment and try again.";
        return Ok(Some((429, text)));
    }
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let row = sqlx::query(
        "SELECT * FROM push_devices WHERE workspace_id=$1 AND actor_id=$2 AND connection_id=$3",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(p.connection)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    drop(tx);
    let Some(row) = row else {
        return Ok(Some((400, "Notifications are off on this device.")));
    };
    let device = Device::of(&row);
    let note = Note {
        title: "Notifications are on".into(),
        body: "You will hear from Zack here when somebody waits for you.".into(),
        path: PATH.into(),
        urgent: true,
    };
    let who = identity(app, p.workspace).await?;
    let sent = send(app, &who, &device, &note).await;
    settle(app, &device, sent.map(|()| true), None).await?;
    Ok(sent.err().map(|failure| {
        let text = match failure {
            Failure::Later(_) => {
                "The test did not get through. Zack keeps trying with the next message."
            }
            Failure::Gone => "This browser no longer takes messages. Turn them on again.",
            Failure::Refused => "The test was refused. Turn notifications off and on again.",
        };
        (400, text)
    }))
}

// Messages

#[derive(Debug, PartialEq, Eq)]
struct Note {
    title: String,
    body: String,
    path: String,
    /// An agent stands still until this person decides.
    urgent: bool,
}
/// One line for a lock screen.
fn line(text: &str, max: usize) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    let text = words.join(" ");
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text,
    }
}
async fn send(app: &App, who: &Identity, device: &Device, note: &Note) -> Result<(), Failure> {
    let message = serde_json::json!({ "web_push": 8030, "notification": {
        "title": line(&note.title, 160), "body": line(&note.body, 200), "lang": "en", "dir": "auto",
        "navigate": format!("{}{}", app.core.public_origin, note.path), "tag": note.path,
    }});
    app.push
        .send(
            who,
            &app.core.public_origin,
            &device.address,
            &note.path,
            note.urgent,
            &message.to_string(),
        )
        .await
}
/// Writes down how it went, `Ok(false)` when there was nothing to send. `upto` is how far the log
/// is read after a success. A test has none, and nothing real has to wait for a test.
async fn settle(
    app: &App,
    device: &Device,
    sent: Result<bool, Failure>,
    upto: Option<i64>,
) -> Result<(), ErrorCode> {
    let mut tx = app.scoped(device.who.workspace, device.who.actor).await?;
    // Seconds until the next try, or zero when this message is settled.
    let wait = match sent {
        Err(Failure::Later(wait)) => wait.max(1_i64 << device.attempts.clamp(1, 10)).min(3600),
        _ => 0,
    };
    // The address may have changed while the message was on its way.
    let done = if sent == Err(Failure::Gone) {
        sqlx::query("DELETE FROM push_devices WHERE workspace_id=$1 AND id=$2 AND endpoint=$3")
            .bind(device.who.workspace)
            .bind(device.id)
            .bind(&device.address.endpoint)
            .execute(&mut *tx)
            .await
    } else {
        sqlx::query(
            "UPDATE push_devices SET due_at=now()+make_interval(secs=>$4),
               seen=CASE WHEN $4>0 THEN seen ELSE greatest(seen,coalesce($5,seen)) END,
               attempts=CASE WHEN $4>0 THEN attempts ELSE 0 END,
               told_at=CASE WHEN $5::bigint IS NOT NULL AND ($6 OR $7) THEN now() ELSE told_at END,
               reached_at=CASE WHEN $6 THEN now() ELSE reached_at END,
               failed_at=CASE WHEN $6 THEN NULL WHEN $7 THEN now() ELSE failed_at END
             WHERE workspace_id=$1 AND id=$2 AND endpoint=$3",
        )
        .bind(device.who.workspace)
        .bind(device.id)
        .bind(&device.address.endpoint)
        .bind(wait as f64)
        .bind(upto)
        .bind(sent == Ok(true))
        .bind(sent == Err(Failure::Refused))
        .execute(&mut *tx)
        .await
    };
    done.map_err(db)?;
    tx.commit().await.map_err(db)
}

/// How far the log may be read for a person `$who` of workspace `w` now. Somebody at a computer
/// has two minutes to see the news there. Everybody else gets it after three seconds, which the
/// app needs to say that somebody is at it.
macro_rules! until {
    ($who:literal) => {
        concat!(
            "coalesce((SELECT l.sync_seq FROM sync_log l WHERE l.workspace_id=w.id
                 AND l.created_at<=now()-CASE WHEN ",
            at_computer!($who),
            " THEN interval '2 minutes' ELSE interval '3 seconds' END ORDER BY l.sync_seq DESC LIMIT 1),0)"
        )
    };
}
macro_rules! at_computer {
    ($who:literal) => {
        concat!(
            "EXISTS(SELECT FROM connections k WHERE k.workspace_id=w.id AND k.actor_id=",
            $who,
            " AND k.revoked_at IS NULL AND k.used_at>now()-interval '2 minutes')"
        )
    };
}
/// Whether the log holds anything for device `d` up to `here.upto`. News older than a day is
/// no news.
macro_rules! news {
    () => {
        "(EXISTS(SELECT FROM sync_log l WHERE l.workspace_id=d.workspace_id AND l.sync_seq>d.seen AND l.sync_seq<=here.upto
             AND l.created_at>now()-interval '1 day'
             AND l.signals @> jsonb_build_array(jsonb_build_object('to',jsonb_build_array(d.actor_id::text))))
         OR EXISTS(SELECT FROM audit_events e WHERE e.workspace_id=d.workspace_id AND e.sync_seq>d.seen AND e.sync_seq<=here.upto
             AND e.created_at>now()-interval '1 day'
             AND e.safe_changes @> jsonb_build_array(jsonb_build_object('field','assignee','after',d.actor_id::text))))"
    };
}

/// Until the server stops. A round that breaks costs that round only.
pub(crate) async fn run(app: Arc<App>, mut stop: watch::Receiver<bool>) {
    while !*stop.borrow() {
        let app = app.clone();
        let round = tokio::spawn(async move {
            match app.home().await? {
                Some(workspace) => tick(&app, workspace).await,
                None => Ok(false),
            }
        });
        let pause = match round.await {
            Ok(Ok(true)) => continue,
            Ok(Ok(false)) => 2,
            _ => {
                tracing::warn!("Notifications are waiting, trying again");
                30
            }
        };
        tokio::select! {
            _ = stop.changed() => return,
            () = tokio::time::sleep(Duration::from_secs(pause)) => {}
        }
    }
}
/// Serves the one device that waits longest. False when no device has news.
async fn tick(app: &App, workspace: Id) -> Result<bool, ErrorCode> {
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    let signed_in = signed_in_sql("c");
    // Two servers never take the same device, and a server that dies gives it back.
    let claimed = sqlx::query(&format!(
        "UPDATE push_devices t SET attempts=t.attempts+1,due_at=now()+interval '60 seconds' FROM (
           SELECT d.id,here.upto,here.busy FROM push_devices d JOIN workspaces w ON w.id=d.workspace_id
           JOIN actors a ON a.workspace_id=d.workspace_id AND a.id=d.actor_id
           JOIN connections c ON c.workspace_id=d.workspace_id AND c.id=d.connection_id AND {signed_in}
           CROSS JOIN LATERAL (SELECT (now() AT TIME ZONE a.slack_zone)::time AS clock,{busy} AS busy,{until} AS upto) here
           WHERE d.workspace_id=$1 AND d.due_at<=now() AND (d.told_at IS NULL OR d.told_at<=now()-{PAUSE})
             AND NOT CASE WHEN a.slack_start<=a.slack_end THEN clock>=a.slack_start AND clock<a.slack_end
                          ELSE clock>=a.slack_start OR clock<a.slack_end END
             AND {news} ORDER BY d.due_at,d.id LIMIT 1 FOR UPDATE OF d SKIP LOCKED) next
         WHERE t.workspace_id=$1 AND t.id=next.id RETURNING t.*,next.upto,next.busy",
        busy = at_computer!("d.actor_id"),
        until = until!("d.actor_id"),
        news = news!(),
    ))
    .bind(workspace)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let Some(row) = claimed else {
        // Keep the next look short, and forget browsers in which nobody is signed in any more.
        sqlx::query(concat!(
            "UPDATE push_devices d SET seen=next.upto FROM (
               SELECT d.id,here.upto FROM push_devices d JOIN workspaces w ON w.id=d.workspace_id
               CROSS JOIN LATERAL (SELECT ",
            until!("d.actor_id"),
            " AS upto) here WHERE d.workspace_id=$1 AND d.seen<here.upto-100 AND NOT ",
            news!(),
            ") next WHERE d.workspace_id=$1 AND d.id=next.id"
        ))
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        sqlx::query(&format!(
            "DELETE FROM push_devices d USING connections c WHERE d.workspace_id=$1 AND c.workspace_id=$1
             AND c.id=d.connection_id AND NOT {signed_in}"
        ))
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        tx.commit().await.map_err(db)?;
        return Ok(false);
    };
    tx.commit().await.map_err(db)?;
    let device = Device::of(&row);
    let upto: i64 = row.get("upto");
    let sent = match news_for(app, &device, row.get("seen"), upto, row.get("busy")).await? {
        Some(note) => {
            let who = identity(app, workspace).await?;
            send(app, &who, &device, &note).await.map(|()| true)
        }
        None => Ok(false),
    };
    settle(app, &device, sent, Some(upto)).await?;
    Ok(true)
}

/// The one message about everything between two places in the log, as it stands now. Nothing
/// that was settled in the meantime is in it.
async fn news_for(
    app: &App,
    device: &Device,
    since: i64,
    upto: i64,
    busy: bool,
) -> Result<Option<Note>, ErrorCode> {
    let p = device.who;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let news: Vec<(String, String)> = sqlx::query_as(
        "SELECT what,subject FROM (
           SELECT s->>'kind' AS what,s->>'subject' AS subject,l.sync_seq AS seq
           FROM sync_log l,jsonb_array_elements(l.signals) s
           WHERE l.workspace_id=$1 AND l.sync_seq>$3 AND l.sync_seq<=$4 AND l.created_at>now()-interval '1 day'
             AND s->'to' ? $2::uuid::text AND s->>'kind' IN ('approval','answer','outcome')
           UNION ALL
           SELECT 'assigned',e.subjects[1],e.sync_seq FROM audit_events e
           JOIN actors a ON a.workspace_id=e.workspace_id AND a.id=e.actor_id AND a.kind='human'
           WHERE e.workspace_id=$1 AND e.sync_seq>$3 AND e.sync_seq<=$4 AND e.created_at>now()-interval '1 day'
             AND e.actor_id<>$2 AND e.op<>'event.undo' AND cardinality(e.subjects)>0
             AND e.safe_changes @> jsonb_build_array(jsonb_build_object('field','assignee','after',$2::uuid::text))
         ) news GROUP BY 1,2 ORDER BY max(seq),2,1",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(since)
    .bind(upto)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let mut out: Vec<Note> = vec![];
    let mut needs = None;
    for (what, subject) in news {
        let Some((kind, id)) = subject.split_once(':') else {
            continue;
        };
        let Ok(id) = id.parse::<Id>() else { continue };
        let note = match (what.as_str(), kind) {
            ("approval", "request" | "proposal") => {
                if needs.is_none() {
                    needs = Some(find_needs(&mut tx, &viewer, None, 200).await?);
                }
                let Some(found) = &needs else { continue };
                match found.rows.iter().find(|r| r.get::<Id, _>("id") == id) {
                    Some(row) => Some(decide(&mut tx, p.workspace, row, found.total).await?),
                    None => None,
                }
            }
            ("answer" | "outcome", "request") => answered(&mut tx, p, id).await?,
            ("outcome" | "assigned", "issue") => issue(&mut tx, p, id, what == "assigned").await?,
            _ => None,
        };
        if let Some(note) = note {
            out.retain(|old| old.path != note.path);
            out.push(note);
        }
    }
    if busy {
        // They had their time to answer at the computer. What needs no answer was shown there.
        out.retain(|note| note.urgent);
    }
    if out.len() < 2 {
        return Ok(out.pop());
    }
    let urgent = out.iter().any(|note| note.urgent);
    let title = match needs.filter(|_| urgent).map(|found| found.total) {
        None => format!("{} updates for you", out.len()),
        Some(1) => "1 decision waits for you".into(),
        Some(n) => format!("{n} decisions wait for you"),
    };
    Ok(Some(Note {
        title,
        body: "Open your inbox to see them all.".into(),
        path: "/".into(),
        urgent,
    }))
}
/// A question or a change to approve. Only what the whole workspace may read is quoted, and
/// anything that cannot be told for sure counts as private. `waiting` is how many there are.
async fn decide(
    tx: &mut Tx<'_>,
    workspace: Id,
    row: &PgRow,
    waiting: i64,
) -> Result<Note, ErrorCode> {
    let id: Id = row.get("id");
    let open: bool = sqlx::query_scalar(
        "SELECT coalesce((SELECT r.issue_id IS NULL OR i.scope='workspace' FROM requests r
             LEFT JOIN issues i ON i.workspace_id=r.workspace_id AND i.id=r.issue_id WHERE r.workspace_id=$1 AND r.id=$2),
           (SELECT CASE p.op WHEN 'issue.create' THEN p.frozen_input->'fields'->>'scope'='workspace'
               WHEN 'issue.update' THEN (SELECT i.scope='workspace' FROM issues i WHERE i.workspace_id=$1 AND i.id=p.target_id)
               WHEN 'page.save' THEN (SELECT g.scope='workspace' FROM pages g WHERE g.workspace_id=$1 AND g.id=p.target_id) END
             FROM proposals p WHERE p.workspace_id=$1 AND p.id=$2),false)",
    )
    .bind(workspace)
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let (chip, title, detail) = need_words(row);
    let (title, mut body) = if open {
        (title, format!("{chip} · {detail}"))
    } else {
        (
            "Something waits for your decision".into(),
            "Private work · Open Zack to read it".into(),
        )
    };
    if waiting > 1 {
        let _ = write!(body, " · {waiting} wait for you");
    }
    Ok(Note {
        title,
        body,
        path: format!("/approve/{id}"),
        urgent: true,
    })
}
async fn answered(tx: &mut Tx<'_>, p: Principal, id: Id) -> Result<Option<Note>, ErrorCode> {
    let row: Option<(String, Option<String>, Option<Id>, bool)> = sqlx::query_as(
        "SELECT r.kind,coalesce(r.body->>'question',r.body->>'need'),r.issue_id,
                r.issue_id IS NULL OR coalesce(i.scope='workspace',false)
         FROM requests r LEFT JOIN issues i ON i.workspace_id=r.workspace_id AND i.id=r.issue_id
         WHERE r.workspace_id=$1 AND r.id=$2 AND r.requester_id=$3 AND r.archived_at IS NULL
           AND (r.kind='ask' AND r.state='answered' OR r.kind='handoff' AND r.state='delivered')",
    )
    .bind(p.workspace)
    .bind(id)
    .bind(p.actor)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    Ok(row.map(|(kind, text, issue, open)| Note {
        title: if kind == "ask" {
            "Your question was answered".into()
        } else {
            "Work you handed off is done".into()
        },
        body: text.filter(|_| open).unwrap_or_default(),
        path: issue.map_or_else(|| "/".into(), |issue| format!("/issues/{issue}")),
        urgent: false,
    }))
}
async fn issue(
    tx: &mut Tx<'_>,
    p: Principal,
    id: Id,
    assigned: bool,
) -> Result<Option<Note>, ErrorCode> {
    let row: Option<(i64, String)> = sqlx::query_as(
        "SELECT number,title FROM issues WHERE workspace_id=$1 AND id=$2 AND archived_at IS NULL AND scope='workspace'
         AND CASE WHEN $4 THEN assignee_id=$3 AND status NOT IN ('done','canceled') ELSE status='done' END",
    )
    .bind(p.workspace)
    .bind(id)
    .bind(p.actor)
    .bind(assigned)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    Ok(row.map(|(number, title)| Note {
        title,
        body: if assigned {
            format!("Z-{number} is yours now")
        } else {
            format!("Z-{number} is done")
        },
        path: format!("/issues/{id}"),
        urgent: false,
    }))
}

#[cfg(test)]
#[path = "push_tests.rs"]
mod tests;
