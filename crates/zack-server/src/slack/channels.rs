//! A channel that belongs to a project. Its messages, huddle notes and files stand there as dated lines
//! with a link. Nothing else about the channel is kept, and turning it off deletes the lines.
use super::work::{Person, busy, installed, link, named, project};
use super::*;
use std::collections::HashMap;
use zack_core::sources::{self, Said};
use zack_proto::{SourceKind, SourceOf};

/// Stands for the name of a private channel. No channel can be called this.
pub(super) const UNNAMED: &str = "#";
/// This many names are looked up for one message.
const NAMES: usize = 6;

/// How somebody is called: as in Zack, else as in Slack.
async fn name(app: &App, ws: Id, bot: &Secret, uid: &str) -> Option<String> {
    let known = |names: &HashMap<String, String>| names.get(uid).cloned();
    if let Some(name) = app.slack.names.lock().ok().and_then(|n| known(&n)) {
        return Some(name);
    }
    let mut tx = app.scoped(ws, Id::nil()).await.ok()?;
    let here: Option<String> = sqlx::query_scalar(
        "SELECT name FROM actors WHERE workspace_id=$1 AND slack_user_id=$2 AND archived_at IS NULL",
    )
    .bind(ws)
    .bind(uid)
    .fetch_optional(&mut *tx)
    .await
    .ok()?;
    drop(tx);
    let name = match here {
        Some(name) => name,
        None => {
            let user = app
                .slack
                .call(bot, "users.info", json!({"user":uid}))
                .await
                .ok()?;
            let user = &user["user"];
            [
                &user["profile"]["display_name"],
                &user["real_name"],
                &user["name"],
            ]
            .into_iter()
            .filter_map(Value::as_str)
            .find(|n| !n.trim().is_empty())?
            .to_owned()
        }
    };
    if let Ok(mut names) = app.slack.names.lock() {
        if names.len() >= 2000 {
            names.clear();
        }
        names.insert(uid.to_owned(), name.clone());
    }
    Some(name)
}

pub(super) struct Spoken {
    pub author: Option<String>,
    pub text: String,
}
/// Who wrote a message and what, with names in place of IDs.
pub(super) async fn spoken(app: &App, ws: Id, bot: &Secret, message: &Value) -> Spoken {
    let raw = message["text"].as_str().unwrap_or_default();
    let author = match message["user"].as_str() {
        Some(uid) => name(app, ws, bot, uid).await,
        None => message["username"].as_str().map(str::to_owned),
    };
    let mut names = HashMap::new();
    for found in raw.split("<@").skip(1) {
        let id = found.split(['>', '|']).next().unwrap_or_default();
        let plain =
            !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric());
        if plain && names.len() < NAMES && !names.contains_key(id) {
            match name(app, ws, bot, id).await {
                Some(name) => drop(names.insert(id.to_owned(), name)),
                // Slack is not asked while sending is off.
                None if !app.slack.sends() => {
                    names.insert(id.to_owned(), words::someone().to_owned());
                }
                None => {}
            }
        }
    }
    Spoken {
        author,
        text: named(raw, &names),
    }
}

/// "This channel belongs to …". The channel reads it before the first line is kept.
pub(super) async fn tie(
    app: &App,
    person: &Person,
    sent: Sent<'_>,
    place: Option<String>,
    wanted: &str,
) -> Result<String, String> {
    let late = |e| busy(e).to_owned();
    let mut tx = app.scoped(person.ws, person.actor).await.map_err(late)?;
    // Two owners at the same moment: the second one tries again and then reads whose it is.
    if !hold(&mut tx, person.connector, sent.channel, false)
        .await
        .map_err(late)?
    {
        return Err(words::busy().into());
    }
    let fresh = pressed(&mut tx, person, sent.press).await.map_err(late)?;
    let (told, hint) = match tying(app, &mut tx, person, &sent, place, wanted, fresh).await {
        Ok(hint) => (Ok(words::heard().into()), Some(hint)),
        Err(No::Said(text)) => (Err(text), None),
        // Nothing is remembered, so the same press can be tried again.
        Err(No::Busy) => return Err(words::busy().into()),
    };
    // A refusal is an answer too: the same press later may not do what it did not do now.
    tx.commit().await.map_err(|e| late(db(e)))?;
    if let Some(hint) = hint {
        app.core.publish_hint(hint);
    }
    told
}
/// What came with a command, besides its words.
pub(super) struct Sent<'a> {
    pub channel: &'a str,
    pub called: &'a str,
    pub press: &'a str,
}
/// Why a channel was not tied.
enum No {
    Said(String),
    Busy,
}
impl From<&str> for No {
    fn from(text: &str) -> Self {
        Self::Said(text.into())
    }
}
impl From<ErrorCode> for No {
    fn from(_: ErrorCode) -> Self {
        Self::Busy
    }
}
async fn tying(
    app: &App,
    tx: &mut Tx<'_>,
    person: &Person,
    sent: &Sent<'_>,
    place: Option<String>,
    wanted: &str,
    fresh: bool,
) -> Result<zack_proto::Hint, No> {
    let (channel, called) = (sent.channel, sent.called);
    work::listed(app, person)?;
    if person.role != "owner" {
        return Err(words::owners_tie().into());
    }
    // What is said there from now on goes to Zack.
    match crate::gate::slack(tx, person.ws, person.actor).await {
        Err(ErrorCode::Forbidden) => return Err(words::driven().into()),
        asked => asked?,
    }
    let direct =
        channel.starts_with('D') || called == "directmessage" || called.starts_with("mpdm-");
    let place = place.filter(|_| !direct).ok_or(words::only_channels())?;
    // If the database failed in there, the commit afterwards keeps nothing.
    let (project, shown) = project(tx, person.ws, wanted).await.map_err(No::Said)?;
    let tied: Option<(Id, String)> = sqlx::query_as(
        "SELECT p.id,p.name FROM slack_channels s JOIN projects p ON p.workspace_id=s.workspace_id AND p.id=s.project_id
         WHERE s.workspace_id=$1 AND s.connector_id=$2 AND s.channel=$3",
    )
    .bind(person.ws)
    .bind(person.connector)
    .bind(channel)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    // What stands in a project goes only when somebody says stop.
    if let Some((id, name)) = tied {
        let name = work::literal(&name);
        return Err(No::Said(match id == project {
            true => words::tied_already(&name),
            false => words::tied_elsewhere(&name),
        }));
    }
    if !fresh {
        return Err(words::not_tied().into());
    }
    // Zack hears nothing in a channel it is not in.
    let args = json!({"channel":channel,"limit":1});
    match app
        .slack
        .call(&person.bot, "conversations.history", args)
        .await
    {
        Ok(_) => {}
        Err(Failure::Permanent("not_in_channel" | "missing_scope")) => {
            return Err(words::invite().into());
        }
        Err(_) => return Err(No::Busy),
    }
    say(app, person, channel, &words::tied(&work::literal(&shown))).await?;
    let name = match called {
        "" | "privategroup" => UNNAMED,
        name => name,
    };
    lock(tx, person.ws).await?;
    // It counts from here, not from before the notice.
    sqlx::query(
        "INSERT INTO slack_channels(workspace_id,connector_id,project_id,creator_id,channel,name,place,created_at)
         VALUES($1,$2,$3,$4,$5,$6,$7,clock_timestamp())",
    )
    .bind(person.ws)
    .bind(person.connector)
    .bind(project)
    .bind(person.actor)
    .bind(channel)
    .bind(sources::short(name, 160))
    .bind(place)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let on = [("project", project)];
    Ok(crate::oauth::record(tx, person.ws, person.actor, None, "slack.tie", &on).await?)
}
/// Tying and ending the same channel happen one after the other. False if somebody else is at it and
/// this one does not wait.
async fn hold(
    tx: &mut Tx<'_>,
    connector: Id,
    channel: &str,
    wait: bool,
) -> Result<bool, ErrorCode> {
    let key = format!("slack-tie/{connector}/{channel}");
    if wait {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(key)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        return Ok(true);
    }
    sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1,0))")
        .bind(key)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)
}
/// False if this press of the command was obeyed before.
async fn pressed(tx: &mut Tx<'_>, person: &Person, press: &str) -> Result<bool, ErrorCode> {
    let name = format!("command:{press}");
    Ok(press.is_empty() || mark(tx, person.ws, person.connector, &name).await?)
}
/// Takes the tie and, through its trigger, every line away. Says which project it was.
async fn untie(
    tx: &mut Tx<'_>,
    ws: Id,
    connector: Id,
    channel: &str,
) -> Result<Option<Id>, ErrorCode> {
    sqlx::query_scalar(
        "DELETE FROM slack_channels WHERE workspace_id=$1 AND connector_id=$2 AND channel=$3 RETURNING project_id",
    )
    .bind(ws)
    .bind(connector)
    .bind(channel)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)
}
async fn say(app: &App, person: &Person, channel: &str, text: &str) -> Result<(), ErrorCode> {
    let message = json!({"channel":channel,"text":text,"unfurl_links":false});
    let sent = app
        .slack
        .call(&person.bot, "chat.postMessage", message)
        .await;
    sent.map(drop).map_err(|_| Unavailable)
}
pub(super) async fn stop(app: &App, person: &Person, sent: Sent<'_>) -> Result<String, String> {
    let late = |e| busy(e).to_owned();
    let mut tx = app.scoped(person.ws, person.actor).await.map_err(late)?;
    hold(&mut tx, person.connector, sent.channel, true)
        .await
        .map_err(late)?;
    let fresh = pressed(&mut tx, person, sent.press).await.map_err(late)?;
    if !matches!(person.role.as_str(), "owner" | "admin") {
        tx.commit().await.map_err(|e| late(db(e)))?;
        return Err(words::admins_stop().into());
    }
    let project = match fresh {
        true => {
            let who = (person.ws, person.actor, None);
            let done = end(app, tx, who, person.connector, sent.channel).await;
            done.map_err(late)?
        }
        false => None,
    };
    let project = project.ok_or(words::not_tied())?;
    let text = words::untied(&work::literal(&project));
    let _ = say(app, person, sent.channel, &text).await;
    Ok(words::ended().into())
}
/// Deletes first. That the channel hears of it can fail, the deleting may not wait for that. The press
/// that asked for it is remembered in the same transaction, so what failed can be asked again.
async fn end(
    app: &App,
    mut tx: Tx<'_>,
    (ws, actor, connection): (Id, Id, Option<Id>),
    connector: Id,
    channel: &str,
) -> Result<Option<String>, ErrorCode> {
    lock(&mut tx, ws).await?;
    let Some(project) = untie(&mut tx, ws, connector, channel).await? else {
        tx.commit().await.map_err(db)?;
        return Ok(None);
    };
    let name = sqlx::query_scalar("SELECT name FROM projects WHERE workspace_id=$1 AND id=$2")
        .bind(ws)
        .bind(project)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    let on = [("project", project)];
    let hint = crate::oauth::record(&mut tx, ws, actor, connection, "slack.untie", &on).await?;
    tx.commit().await.map_err(db)?;
    app.core.publish_hint(hint);
    Ok(Some(name))
}
/// The same from the page, where the person is signed in.
pub(super) async fn end_here(app: &App, p: Principal, tie: Id) -> Result<(), ErrorCode> {
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let row = sqlx::query(
        "SELECT c.*,s.channel,s.connector_id FROM slack_channels s JOIN connectors c ON c.workspace_id=s.workspace_id
         AND c.id=s.connector_id WHERE s.workspace_id=$1 AND s.id=$2",
    )
    .bind(p.workspace)
    .bind(tie)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let Some(row) = row else { return Ok(()) };
    let (connector, channel): (Id, String) = (row.get("connector_id"), row.get("channel"));
    hold(&mut tx, connector, &channel, true).await?;
    let who = (p.workspace, p.actor, Some(p.connection));
    let done = end(app, tx, who, connector, &channel).await?;
    if let (Some(project), Some(root)) = (done, app.core.root.as_ref())
        && let Ok(bot) = token(root, &row)
    {
        let person = Person {
            ws: p.workspace,
            actor: p.actor,
            role: String::new(),
            connector,
            bot,
            language: None,
        };
        let _ = say(
            app,
            &person,
            &channel,
            &words::untied(&work::literal(&project)),
        )
        .await;
    }
    Ok(())
}

/// What an event says about the lines of a channel.
enum News<'a> {
    New(&'a Value),
    Changed(&'a Value),
    Gone(&'a str),
}
fn news(event: &Value) -> Option<News<'_>> {
    // The notes of a huddle come from Slack itself, everything else from a bot is not what was said.
    let counts =
        |m: &Value| m["bot_id"].is_null() && m["user"].is_string() || m["user"] == "USLACKBOT";
    Some(match event["subtype"].as_str() {
        None | Some("file_share" | "thread_broadcast" | "me_message" | "huddle_thread") => {
            News::New(event).when(counts(event))?
        }
        Some("message_changed") => {
            let message = &event["message"];
            // A deleted message with answers below it stays as a gravestone.
            if message["subtype"] == "tombstone" {
                News::Gone(message["ts"].as_str()?)
            } else {
                News::Changed(message).when(counts(message))?
            }
        }
        Some("message_deleted") => News::Gone(event["deleted_ts"].as_str()?),
        _ => return None,
    })
}
impl News<'_> {
    fn when(self, yes: bool) -> Option<Self> {
        yes.then_some(self)
    }
    fn ts(&self) -> Option<&str> {
        match self {
            Self::New(m) | Self::Changed(m) => m["ts"].as_str(),
            Self::Gone(ts) => Some(ts),
        }
    }
}
fn moment(ts: &str) -> Option<zack_proto::Time> {
    let (seconds, part) = ts.split_once('.').unwrap_or((ts, "0"));
    let micros: u32 = format!("{part:0<6}").get(..6)?.parse().ok()?;
    chrono::DateTime::from_timestamp(seconds.parse().ok()?, micros * 1000)
}
/// Notes of a huddle are a canvas. Slack does not document how to tell, its name does.
fn huddle(name: &str) -> bool {
    name.trim_start().to_lowercase().starts_with("huddle")
}

/// A message event. Of a channel that belongs to no project nothing is kept, not even that it came.
pub(crate) async fn heard(
    app: &App,
    team: &str,
    id: &str,
    event: &Value,
) -> Result<&'static str, ErrorCode> {
    let (Some(channel), Some(news)) = (event["channel"].as_str(), news(event)) else {
        return Ok("ignored");
    };
    let Some(ts) = news.ts() else {
        return Ok("ignored");
    };
    let Some(connection) = installed(app, team).await? else {
        return Ok("ignored");
    };
    let (ws, connector): (Id, Id) = (connection.get("workspace_id"), connection.get("id"));
    const TIED: &str = "SELECT id,project_id,place,created_at FROM slack_channels WHERE workspace_id=$1 AND connector_id=$2 AND channel=$3";
    let mut tx = app.scoped(ws, Id::nil()).await?;
    let tied = sqlx::query(TIED).bind(ws).bind(connector).bind(channel);
    if tied.fetch_optional(&mut *tx).await.map_err(db)?.is_none() {
        return Ok("ignored");
    }
    drop(tx);
    // Names can need Slack, so they come before anything is locked.
    let said = match &news {
        News::New(m) | News::Changed(m) => {
            let bot = token(app.core.root.as_ref().ok_or(Unavailable)?, &connection)?;
            Some((*m, spoken(app, ws, &bot, m).await))
        }
        News::Gone(_) => None,
    };
    let mut tx = app.scoped(ws, Id::nil()).await?;
    // Turning off waits for this and then deletes it, or this finds nothing to write to.
    let held = format!("{TIED} FOR SHARE");
    let tie = sqlx::query(&held).bind(ws).bind(connector).bind(channel);
    let Some(tie) = tie.fetch_optional(&mut *tx).await.map_err(db)? else {
        return Ok("ignored");
    };
    if !mark(&mut tx, ws, connector, id).await? {
        return Ok("duplicate");
    }
    let external = format!("{channel}/{ts}");
    // One after the other for the same message, whatever order Slack delivers in.
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('slack-line/'||$1::text||'/'||$2,0))",
    )
    .bind(connector)
    .bind(&external)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    // Slack sends again what it could not deliver, so an old text can come after its end.
    let passed = |what: &str| format!("{what}:{external}");
    match &news {
        News::New(_)
            if over(&mut tx, ws, connector, &[passed("gone"), passed("changed")]).await? =>
        {
            return Ok("ignored");
        }
        News::Changed(_) if over(&mut tx, ws, connector, &[passed("gone")]).await? => {
            return Ok("ignored");
        }
        News::New(_) => {}
        News::Changed(m) => {
            let edited = m["edited"]["ts"].as_str().unwrap_or(ts);
            if !newest(&mut tx, ws, connector, &passed("changed"), edited).await? {
                tx.commit().await.map_err(db)?;
                return Ok("ignored");
            }
        }
        News::Gone(_) => {
            mark(&mut tx, ws, connector, &passed("gone")).await?;
        }
    }
    sources::gone(&mut tx, ws, SourceOf::Slack, &external).await?;
    if let Some((message, said)) = said
        && let Some(at) = moment(ts)
        // What was said before the channel read the notice stays in Slack.
        && at >= tie.get::<zack_proto::Time, _>("created_at") - chrono::Duration::seconds(1)
    {
        let place = tie.get::<&str, _>("place");
        let link = link(place, ts, message["thread_ts"].as_str());
        let room = message["subtype"] == "huddle_thread";
        let line = Said {
            project: tie.get("project_id"),
            source: SourceOf::Slack,
            kind: if room {
                SourceKind::Huddle
            } else {
                SourceKind::Message
            },
            external: &external,
            origin: Some(tie.get("id")),
            at,
            author: said
                .author
                .as_deref()
                .filter(|_| message["user"] != "USLACKBOT"),
            title: if room && said.text.trim().is_empty() {
                words::huddle()
            } else {
                &said.text
            },
            link: link.as_deref(),
        };
        sources::put(&mut tx, ws, &line).await?;
        for file in message["files"].as_array().into_iter().flatten().take(20) {
            let Some(id) = file["id"].as_str().filter(|id| id.len() <= 80) else {
                continue;
            };
            let name = [&file["title"], &file["name"]]
                .into_iter()
                .filter_map(Value::as_str);
            let name = name
                .map(str::trim)
                .find(|n| !n.is_empty())
                .unwrap_or(words::a_file());
            let external = format!("{external}/{id}");
            let kind = if huddle(name) {
                SourceKind::Huddle
            } else {
                SourceKind::File
            };
            let line = Said {
                kind,
                external: &external,
                title: name,
                link: file["permalink"].as_str().or(link.as_deref()),
                ..line.clone()
            };
            sources::put(&mut tx, ws, &line).await?;
        }
    }
    tx.commit().await.map_err(db)?;
    Ok("accepted")
}
/// Remembers that something arrived, without a word of it. False if it had before.
async fn mark(tx: &mut Tx<'_>, ws: Id, connector: Id, name: &str) -> Result<bool, ErrorCode> {
    let new = sqlx::query(
        "INSERT INTO connector_deliveries(workspace_id,connector_id,delivery_id,body_digest,safe_payload,attempts,state)
         VALUES($1,$2,$3,$4,'{\"type\":\"message\"}',1,'processed') ON CONFLICT(workspace_id,connector_id,delivery_id) DO NOTHING",
    )
    .bind(ws)
    .bind(connector)
    .bind(name)
    .bind(sha256(name.as_bytes()).as_slice())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(new.rows_affected() == 1)
}
/// Remembers when a message was last edited. False if something newer is known.
async fn newest(
    tx: &mut Tx<'_>,
    ws: Id,
    connector: Id,
    name: &str,
    edited: &str,
) -> Result<bool, ErrorCode> {
    let at = moment(edited).ok_or(InvalidInput)?.timestamp_micros();
    let new = sqlx::query(
        "INSERT INTO connector_deliveries AS d(workspace_id,connector_id,delivery_id,body_digest,safe_payload,attempts,state)
         VALUES($1,$2,$3,$4,jsonb_build_object('type','message','edited',$5::bigint),1,'processed')
         ON CONFLICT(workspace_id,connector_id,delivery_id) DO UPDATE SET safe_payload=excluded.safe_payload
         WHERE coalesce((d.safe_payload->>'edited')::bigint,0)<=$5",
    )
    .bind(ws)
    .bind(connector)
    .bind(name)
    .bind(sha256(name.as_bytes()).as_slice())
    .bind(at)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(new.rows_affected() == 1)
}
async fn over(tx: &mut Tx<'_>, ws: Id, connector: Id, names: &[String]) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM connector_deliveries WHERE workspace_id=$1 AND connector_id=$2 AND delivery_id=ANY($3))",
    )
    .bind(ws)
    .bind(connector)
    .bind(names)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}
