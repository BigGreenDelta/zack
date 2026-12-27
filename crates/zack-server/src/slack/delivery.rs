use super::{Failure::*, *};
use std::sync::Arc;
use tokio::sync::watch;

pub(super) fn audience(app: &App) -> Option<Vec<Id>> {
    match app.config.slack_delivery.as_deref()? {
        "all" => Some(vec![]),
        list => list.split(',').map(|s| s.trim().parse().ok()).collect(),
    }
}

// Serialize activation with domain commits and other server starts. During
// downtime an already enabled workspace must retain its live backlog.
async fn activate(app: &App, ws: Id, on: bool) -> Result<(), ErrorCode> {
    let mut tx = app.scoped(ws, Id::nil()).await?;
    let previous: bool =
        sqlx::query_scalar("SELECT slack_active FROM workspaces WHERE id=$1 FOR UPDATE")
            .bind(ws)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
    if previous != on {
        sqlx::query("UPDATE notification_outbox SET status='skipped',reason='disabled',lease=NULL,claim_until=NULL
            WHERE workspace_id=$1 AND status IN ('pending','claimed','failed')")
            .bind(ws).execute(&mut *tx).await.map_err(db)?;
        sqlx::query("UPDATE workspaces SET slack_active=$2 WHERE id=$1")
            .bind(ws)
            .bind(on)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    tx.commit().await.map_err(db)
}

async fn start(app: &App) -> Result<Option<Id>, ErrorCode> {
    let on = audience(app).is_some();
    let Some(ws) = app.home().await? else {
        return if on { Err(NotFound) } else { Ok(None) };
    };
    activate(app, ws, on).await?;
    if !on {
        return Ok(None);
    }
    if let Some(value) = &app.config.slack_bot_token {
        let mut tx = app.scoped(ws, Id::nil()).await?;
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM connectors WHERE workspace_id=$1 AND slack_bot IS NOT NULL
            AND (slack_env_digest=$2 OR (enabled AND slack_env_digest IS NULL)))",
        )
        .bind(ws)
        .bind(sha256(value.as_bytes()).as_slice())
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
        drop(tx);
        if !known {
            connect(app, ws, None, Secret::new(value.clone())?).await?;
        }
    }
    Ok(Some(ws))
}
pub(crate) async fn run(app: Arc<App>, mut stop: watch::Receiver<bool>) {
    let mut hints = app.core.subscribe_hints();
    let mut active = None;
    while !*stop.borrow() {
        if active.is_none() {
            match start(&app).await {
                Ok(Some(ws)) => active = Some(ws),
                Ok(None) => return,
                Err(_) => {
                    tracing::warn!("Slack initialization deferred");
                    tokio::select! {_=stop.changed()=>return,_=tokio::time::sleep(Duration::from_secs(30))=>continue}
                }
            }
        }
        match tick(&app, active.expect("started")).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(_) => tracing::warn!("Slack queue unavailable"),
        }
        tokio::select! {_=stop.changed()=>return,_=hints.recv()=>{},_=tokio::time::sleep(Duration::from_millis(500))=>{}}
    }
}

struct Job {
    ws: Id,
    id: Id,
    lease: Id,
    connector: Id,
    person: Id,
    item: String,
    event: String,
    attempt: i32,
    uncertain: bool,
    reason: Option<String>,
    dm: Option<String>,
}
async fn claim(app: &App, ws: Id) -> Result<Option<Job>, ErrorCode> {
    let mut tx = app.scoped(ws, Id::nil()).await?;
    let row=sqlx::query(
        "WITH candidate AS (
           SELECT o.id FROM notification_outbox o JOIN workspaces w ON w.id=o.workspace_id
           WHERE o.workspace_id=$1 AND w.slack_active AND o.item IS NOT NULL AND
           ((o.status='pending' AND o.available_at<=now()) OR (o.status='claimed' AND o.claim_until<=now()))
           AND NOT EXISTS (SELECT FROM notification_outbox p WHERE p.workspace_id=o.workspace_id
             AND p.connector_id=o.connector_id AND p.recipient=o.recipient AND p.item=o.item
             AND p.status IN ('pending','claimed') AND (p.commit_seq,p.id)<(o.commit_seq,o.id))
           ORDER BY o.available_at,o.id LIMIT 1 FOR UPDATE OF o SKIP LOCKED)
         UPDATE notification_outbox o SET status='claimed',lease=gen_random_uuid(),
         claim_until=now()+interval '60 seconds',attempts=attempts+1 FROM candidate c
         WHERE o.workspace_id=$1 AND o.id=c.id RETURNING o.*")
        .bind(ws).fetch_optional(&mut *tx).await.map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(row.map(|r| Job {
        ws,
        id: r.get("id"),
        lease: r.get("lease"),
        connector: r.get("connector_id"),
        person: r.get("recipient"),
        item: r.get("item"),
        event: r.get::<Value, _>("template_args")["event"]
            .as_str()
            .unwrap_or_default()
            .into(),
        attempt: r.get("attempts"),
        uncertain: r.get("uncertain"),
        reason: r.get("reason"),
        dm: r.get("dm"),
    }))
}

fn disposition(failure: Failure, attempt: i32, jitter: u8) -> (&'static str, &'static str, i64) {
    match failure {
        Skip(reason) => ("skipped", reason, 0),
        Quiet(delay) => ("pending", "quiet_hours", delay),
        Retry(reason, after) if attempt < 8 => (
            "pending",
            reason,
            after.max((1_i64 << attempt) + i64::from(jitter % 4)),
        ),
        Retry(reason, _) | Permanent(reason) => ("parked", reason, 0),
        Storage => disposition(Retry("unavailable", 0), attempt, jitter),
        Revoked => ("parked", "reconnect", 0),
    }
}
async fn tick(app: &App, ws: Id) -> Result<bool, ErrorCode> {
    let Some(j) = claim(app, ws).await? else {
        return Ok(false);
    };
    let result = deliver(app, &j).await;
    let (state, why, seconds, ts) = match result {
        Ok(ts) => ("sent", None, 0, Some(ts)),
        Err(f) => {
            let (state, why, seconds) = disposition(f, j.attempt, crate::keys::random::<1>()[0]);
            (state, Some(why), seconds, None)
        }
    };
    let mut tx = app.scoped(ws, Id::nil()).await?;
    // Only an explicit rejection releases a post intent. After a timeout,
    // a dropped response or a lost commit, reconcile before any further POST.
    sqlx::query("UPDATE notification_outbox SET status=$4,reason=$5,provider_receipt=$6,
        claim_until=NULL,lease=NULL,available_at=now()+make_interval(secs=>$7),
        uncertain=uncertain AND NOT $8,attempts=attempts-CASE WHEN $5='quiet_hours' THEN 1 ELSE 0 END
        WHERE workspace_id=$1 AND id=$2 AND lease=$3 AND status='claimed'")
      .bind(ws).bind(j.id).bind(j.lease).bind(state).bind(why).bind(ts)
      .bind(seconds as f64).bind(state=="sent" || (!j.uncertain && why==Some("rate_limited")))
      .execute(&mut *tx).await.map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(true)
}

async fn deliver(app: &App, j: &Job) -> Result<String, Failure> {
    let mut tx = app.scoped(j.ws, j.person).await?;
    let row = sqlx::query(
        "SELECT * FROM connectors WHERE workspace_id=$1 AND id=$2 AND enabled
        AND slack_bot IS NOT NULL AND archived_at IS NULL",
    )
    .bind(j.ws)
    .bind(j.connector)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Skip("disconnected"))?;
    drop(tx);
    let bot = token(app.core.root.as_ref().ok_or(Storage)?, &row)?;
    let result = send(app, j, &row, &bot).await;
    if matches!(result, Err(Revoked)) {
        disconnect(app, j.ws, j.connector, row.get("rev"), "reconnect").await?;
    }
    result
}

async fn recipient(app: &App, j: &Job) -> Result<(String, String), Failure> {
    if !audience(app).is_some_and(|ids| ids.is_empty() || ids.contains(&j.person)) {
        return Err(Skip("not_enabled"));
    }
    let mut tx = app.scoped(j.ws, j.person).await?;
    let row=sqlx::query(
        "SELECT a.*,local_time::time AS t,
          ceil(extract(epoch FROM (((local_time::date+slack_end+
           CASE WHEN local_time::time>=slack_end THEN interval '1 day' ELSE interval '0' END)
           AT TIME ZONE slack_zone)-now())))::bigint AS delay
         FROM actors a CROSS JOIN LATERAL (SELECT now() AT TIME ZONE a.slack_zone AS local_time) l
         WHERE a.workspace_id=$1 AND a.id=$2 AND a.kind='human' AND a.enabled AND a.archived_at IS NULL
          AND NOT EXISTS(SELECT FROM removed_logins r WHERE r.workspace_id=a.workspace_id AND lower(r.email)=lower(a.verified_email))")
        .bind(j.ws).bind(j.person).fetch_optional(&mut *tx).await?.ok_or(Permanent("user_unavailable"))?;
    if row.get::<bool, _>("slack_muted") {
        return Err(Skip("muted"));
    }
    let (start, end, now): (chrono::NaiveTime, chrono::NaiveTime, chrono::NaiveTime) =
        (row.get("slack_start"), row.get("slack_end"), row.get("t"));
    if if start <= end {
        now >= start && now < end
    } else {
        now >= start || now < end
    } {
        return Err(Quiet(row.get::<i64, _>("delay").max(60)));
    }
    let email = row
        .get::<Option<String>, _>("verified_email")
        .ok_or(Permanent("unverified"))?;
    let uid = row
        .get::<Option<String>, _>("slack_user_id")
        .ok_or(Permanent("unmatched"))?;
    Ok((uid, email))
}

async fn send(app: &App, j: &Job, installation: &PgRow, bot: &Secret) -> Result<String, Failure> {
    let team = installation.get::<&str, _>("external_account_id");
    let (uid, email) = recipient(app, j).await?;
    let user = app
        .slack
        .call(bot, "users.info", json!({"user":uid}))
        .await?;
    if !member(&user["user"], team)
        .is_some_and(|(id, e)| id == uid && e.eq_ignore_ascii_case(&email))
    {
        return Err(Permanent("user_unavailable"));
    }
    let opened = app
        .slack
        .call(bot, "conversations.open", json!({"users":uid}))
        .await?;
    let channel = opened["channel"]["id"]
        .as_str()
        .filter(|s| s.starts_with('D'))
        .ok_or(Permanent("invalid_dm"))?;
    if j.uncertain {
        if j.dm.as_deref() != Some(channel) {
            return Err(Permanent("dm_changed"));
        }
        let history = app
            .slack
            .call(
                bot,
                "conversations.history",
                json!({"channel":channel,"limit":100}),
            )
            .await?;
        let messages = history["messages"]
            .as_array()
            .ok_or(Permanent("unknown_delivery"))?;
        let marker = j.id.to_string();
        if let Some(ts) = messages
            .iter()
            .find(|m| {
                m["bot_id"] == installation.get::<&str, _>("slack_bot")
                    && m["blocks"][0]["block_id"] == marker
            })
            .and_then(|m| m["ts"].as_str())
        {
            return Ok(ts.into());
        }
        if j.reason.as_deref() != Some("post_5xx") || history["has_more"] != false {
            return Err(Permanent("unknown_delivery"));
        }
    }
    if recipient(app, j).await? != (uid, email) {
        return Err(Skip("membership_changed"));
    }
    let mut tx = app.scoped(j.ws, j.person).await?;
    let previous:Option<String>=sqlx::query_scalar("SELECT provider_receipt FROM notification_outbox
        WHERE workspace_id=$1 AND connector_id=$2 AND item=$3 AND recipient=$4 AND dm=$5 AND status='sent'
        ORDER BY commit_seq DESC LIMIT 1")
      .bind(j.ws).bind(j.connector).bind(&j.item).bind(j.person).bind(channel).fetch_optional(&mut *tx).await?;
    if previous.is_none() && j.event == "edit" {
        return Err(Skip("no_message"));
    }
    let mut message = render(app, &mut tx, j, previous.is_some()).await?;
    let count=sqlx::query("UPDATE notification_outbox o SET dm=$4,uncertain=$5,reason=NULL
        FROM connectors c,workspaces w WHERE o.workspace_id=$1 AND o.id=$2 AND o.lease=$3 AND o.status='claimed'
        AND o.claim_until>now()+interval '10 seconds' AND w.id=$1 AND w.slack_active
        AND c.workspace_id=w.id AND c.id=o.connector_id AND c.enabled AND c.rev=$6 AND c.archived_at IS NULL")
      .bind(j.ws).bind(j.id).bind(j.lease).bind(channel).bind(previous.is_none()).bind(installation.get::<i64,_>("rev"))
      .execute(&mut *tx).await?.rows_affected();
    if count != 1 {
        return Err(Skip("lease_changed"));
    }
    tx.commit().await?;
    message["channel"] = json!(channel);
    let method = if let Some(ts) = previous {
        message["ts"] = json!(ts);
        "chat.update"
    } else {
        message["client_msg_id"] = json!(j.id);
        "chat.postMessage"
    };
    let reply = match app.slack.call(bot, method, message).await {
        // Only a 5xx from the actual post permits another attempt following
        // a complete, negative history lookup. A 5xx on lookup proves nothing.
        Err(Retry("provider_error", delay)) if method == "chat.postMessage" => {
            return Err(Retry("post_5xx", delay));
        }
        other => other?,
    };
    reply["ts"]
        .as_str()
        .map(str::to_owned)
        .ok_or(Retry("malformed_response", 0))
}

fn answer_value(app: &App, outbox: Id, rev: i64, body: &Value, index: usize) -> String {
    let digest = sha256(body.to_string().as_bytes());
    app.keys.sign_token(
        "answer.",
        &[
            outbox.as_bytes().as_slice(),
            &rev.to_be_bytes(),
            &digest,
            &(index as u32).to_be_bytes(),
        ]
        .concat(),
    )
}
pub(crate) fn verify_answer(
    app: &App,
    value: &str,
) -> Result<(Id, i64, [u8; 32], usize), ErrorCode> {
    let bytes = app
        .keys
        .open_token::<60>("answer.", value)
        .ok_or(Forbidden)?;
    Ok((
        Id::from_slice(&bytes[..16]).map_err(|_| Forbidden)?,
        i64::from_be_bytes(bytes[16..24].try_into().unwrap()),
        bytes[24..56].try_into().unwrap(),
        u32::from_be_bytes(bytes[56..].try_into().unwrap()) as usize,
    ))
}

async fn render(app: &App, tx: &mut Tx<'_>, j: &Job, existing: bool) -> Result<Value, Failure> {
    let (kind, id) = j.item.split_once(':').ok_or(Skip("invalid_item"))?;
    let id: Id = id.parse().map_err(|_| Skip("invalid_item"))?;
    let mut buttons = vec![];
    let (text, path) = if kind == "issue" {
        let r=sqlx::query("SELECT number,title,assignee_id,status,scope FROM issues WHERE workspace_id=$1 AND id=$2 AND archived_at IS NULL")
          .bind(j.ws).bind(id).fetch_optional(&mut **tx).await?.ok_or(Skip("removed"))?;
        let assigned = r.get::<Option<Id>, _>("assignee_id") == Some(j.person);
        let status = r.get::<&str, _>("status");
        if r.get::<&str, _>("scope") != "workspace" {
            if !existing {
                return Err(Skip("private"));
            }
            return Ok(
                json!({"text":"Private issue","blocks":[{"type":"section","text":{"type":"plain_text","text":"This issue is now private."}}]}),
            );
        }
        if !existing
            && ((j.event == "issue.assigned"
                && (!assigned || matches!(status, "done" | "canceled")))
                || (j.event == "issue.done" && status != "done"))
        {
            return Err(Skip("superseded"));
        }
        let label = match status {
            "done" => "Completed",
            "canceled" => "Canceled",
            "in_progress" if assigned => "In progress",
            "in_review" if assigned => "In review",
            "backlog" if assigned => "Backlog",
            _ if assigned => "Assigned to you",
            _ => "Assignment changed",
        };
        (
            format!(
                "{label} · Z-{} · {}",
                r.get::<i64, _>("number"),
                r.get::<&str, _>("title")
            ),
            format!("issues/{id}"),
        )
    } else {
        let r = sqlx::query(
            "SELECT r.*,r.deadline>now() AS timely,(r.issue_id IS NULL OR
            (i.scope='workspace' AND i.archived_at IS NULL AND i.id IS NOT NULL)) AS public
            FROM requests r LEFT JOIN issues i ON i.workspace_id=r.workspace_id AND i.id=r.issue_id
            WHERE r.workspace_id=$1 AND r.id=$2 AND r.archived_at IS NULL",
        )
        .bind(j.ws)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Skip("removed"))?;
        let target = r.get::<Option<Id>, _>("target_id") == Some(j.person);
        let state = r.get::<&str, _>("state");
        let body = r.get::<Value, _>("body");
        let text = if target
            && r.get::<&str, _>("kind") == "ask"
            && (state == "fallback" || (state == "pending" && r.get::<bool, _>("timely")))
        {
            if r.get::<bool, _>("public") {
                let options = body["options"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if options.len() <= 24
                    && options
                        .iter()
                        .all(|o| o.as_str().is_some_and(|s| s.chars().count() <= 75))
                    && app.config.slack_signing_secret.is_some()
                {
                    for (i, label) in options.iter().enumerate() {
                        buttons.push(json!({"type":"button","text":{"type":"plain_text","text":label},
                          "action_id":format!("zack.answer.{i}"),"value":answer_value(app,j.id,r.get("rev"),&body,i)}));
                    }
                }
                body["question"]
                    .as_str()
                    .ok_or(Skip("invalid_question"))?
                    .to_owned()
            } else {
                "A private question needs your answer.".into()
            }
        } else if r.get::<Id, _>("requester_id") == j.person
            && matches!(state, "answered" | "delivered")
        {
            let (summary, field) = if state == "delivered" {
                ("Work you handed off is complete.", "need")
            } else {
                ("Your question was answered.", "question")
            };
            match body[field].as_str().filter(|_| r.get::<bool, _>("public")) {
                Some(context) => format!("{summary} {context}"),
                None => summary.to_owned(),
            }
        } else if existing && target {
            format!("Question {state}.")
        } else {
            return Err(Skip("superseded"));
        };
        // The approval page belongs to the target, not the requester.
        let path = if target {
            format!("approve/{id}")
        } else {
            r.get::<Option<Id>, _>("issue_id")
                .filter(|_| r.get::<bool, _>("public"))
                .map(|issue| format!("issues/{issue}"))
                .unwrap_or_default()
        };
        (text, path)
    };
    buttons.push(
        json!({"type":"button","text":{"type":"plain_text","text":"Open in Zack"},
        "action_id":"zack.open","url":format!("{}/{path}",app.core.public_origin)}),
    );
    let mut blocks = vec![];
    let mut chars = text.chars();
    loop {
        let part: String = chars.by_ref().take(2900).collect();
        if part.is_empty() {
            break;
        }
        blocks.push(json!({"type":"section","text":{"type":"plain_text","text":part}}));
    }
    blocks[0]["block_id"] = json!(j.id);
    blocks.push(json!({"type":"actions","elements":buttons}));
    Ok(
        json!({"text":"Zack notification","blocks":blocks,"unfurl_links":false,"unfurl_media":false}),
    )
}

#[cfg(test)]
#[tear_pbt::test]
fn retry_budget_and_terminal_states() {
    use tear_pbt::prelude::*;
    property(
        gens::vec(
            gens::tuple((gens::u8_range(0..=4), gens::u8_range(0..=90))),
            1..=24,
        ),
        |_, trace| {
            let mut attempt = 0;
            for (event, delay) in trace {
                attempt += 1;
                let failure = match event {
                    0 | 1 => Retry("busy", delay.into()),
                    2 => Quiet(60),
                    3 => Skip("muted"),
                    _ => Permanent("removed"),
                };
                let (state, _, wait) = disposition(failure, attempt, delay);
                match failure {
                    Retry(_, minimum) if attempt < 8 => {
                        assert_eq!(state, "pending");
                        assert!(
                            wait >= minimum && wait >= 1 << attempt,
                            "retry after and backoff"
                        );
                    }
                    Quiet(seconds) => {
                        assert_eq!((state, wait), ("pending", seconds));
                        attempt -= 1;
                    }
                    Skip(_) => {
                        assert_eq!(state, "skipped");
                        break;
                    }
                    _ => {
                        assert_eq!(state, "parked");
                        break;
                    }
                }
            }
        },
    )
    .runs(500)
    .check();
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
