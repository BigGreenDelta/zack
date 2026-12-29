use super::*;
use crate::{AppRef, Problem, auth, fields, html, read};
use axum::{
    extract::{Request, State},
    response::Response,
};

pub(crate) async fn settings(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, _) = request.into_parts();
    let caller = auth::authenticate(&app, &parts, &[]).await?;
    if caller.via != auth::Via::Cookie || !caller.human {
        return Err(Forbidden.into());
    }
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let row=sqlx::query("SELECT slack_muted,slack_start::text,slack_end::text,slack_zone,slack_user_id IS NOT NULL AS matched,
        (SELECT coalesce(reason,'unknown') FROM notification_outbox
         WHERE workspace_id=$1 AND recipient=$2 AND status='parked' AND available_at>=now()-interval '24 hours'
         ORDER BY available_at DESC LIMIT 1) AS failure
        FROM actors WHERE workspace_id=$1 AND id=$2")
        .bind(p.workspace).bind(p.actor).fetch_one(&mut *tx).await.map_err(db)?;
    let csrf = html::csrf(&app, &p.connection.to_string(), "/slack");
    let checked = if row.get("slack_muted") {
        "checked"
    } else {
        ""
    };
    let health = delivery::health(&app, &mut tx, p.workspace).await?;
    let age = health["oldest_due_seconds"].as_i64();
    let due = age.map_or_else(String::new, |age| {
        t!("settings.oldest_due_message", age = format!("{age} s"))
    });
    let failure = row.get::<Option<&str>, _>("failure");
    let status = if health["invalid_audience"] == true {
        t!("settings.the_slack_recipient_list_is")
    } else if health["audience_mismatch"] == true {
        t!("settings.servers_have_different_slack_recipient")
    } else if !enabled_for(&app, p.actor) {
        t!("settings.delivery_is_off_for_you")
    } else if row.get("slack_muted") {
        t!("settings.slack_notifications_are_muted")
    } else if health["running"] != true {
        t!("settings.delivery_is_waiting_for_the")
    } else if !row.get::<bool, _>("matched") {
        t!("settings.no_slack_account_matches_your")
    } else if failure.is_some() {
        t!("settings.check_with_your_admin_about")
    } else {
        t!("settings.direct_messages_are_enabled")
    };
    let warning = failure
        .map(|reason| {
            format!(
                "<p>{w0}</p>",
                w0 = t!(
                    "settings.a_message_for_you_could",
                    reason = html::esc(reason)
                )
            )
        })
        .unwrap_or_default();
    let logo = html::mark::one("Slack");
    let current: Option<(Id, i64)> = sqlx::query_as(
        "SELECT id,rev FROM connectors WHERE workspace_id=$1 AND slack_bot IS NOT NULL AND enabled AND archived_at IS NULL",
    )
    .bind(p.workspace)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    // Everything below it means nothing before this was pressed.
    let connect = match caller.admin && current.is_none() {
        true => format!(
            "<a class=\"b\" href=\"/api/slack/install\">{logo}{}</a>",
            t!("settings.connect_slack")
        ),
        false => String::new(),
    };
    let (start, end): (&str, &str) = (row.get("slack_start"), row.get("slack_end"));
    // The same time twice is how the row says that there are none.
    let quiet_off = start == end;
    let mut body = format!(
        r#"<h1>{logo}Slack</h1><p>{status} {due}</p>{warning}{connect}
        <form method="post"><input type="hidden" name="csrf" value="{csrf}">
        <label class="c"><input name="muted" type="checkbox" {checked}> {mute}</label>
        <h2>{quiet}</h2>
        <label class="c"><input name="always" type="checkbox"{always}> {never}</label>
        <div class="hours"><p>{wait}</p>
        <label class="f">{from} <input class="t" name="start" type="time" value="{}" required></label>
        <label class="f">{until} <input class="t" name="end" type="time" value="{}" required></label>
        <label class="f">{zone} <input class="t" name="zone" value="{}" placeholder="Europe/Berlin" required></label></div>
        <button class="p" name="action" value="save">{save}</button></form>"#,
        if quiet_off { "22:00" } else { &start[..5] },
        if quiet_off { "07:00" } else { &end[..5] },
        html::esc(row.get("slack_zone")),
        mute = t!("settings.mute_all_slack_notifications"),
        quiet = t!("settings.quiet_hours"),
        always = if quiet_off { " checked" } else { "" },
        never = t!("settings.no_quiet_hours"),
        wait = t!("settings.messages_wait_until_quiet_hours"),
        from = t!("settings.from"),
        until = t!("html.until"),
        zone = t!("settings.time_zone"),
        save = t!("phone.save")
    );
    if !enabled_for(&app, p.actor) {
        let id = format!("<code>{}</code>", p.actor);
        body.push_str(&format!(
            "<details><summary>{}</summary><p>{}</p></details>",
            t!("calm.for_whoever_runs_it"),
            words::your_id(&id)
        ));
    }
    body.push_str(&channels(&mut tx, p.workspace, &csrf, caller.admin, current.is_some()).await?);
    if caller.admin {
        if let Some((id, rev)) = current {
            body.push_str(&format!(r#"<h2>{w0}</h2><form method="post">
                <input type="hidden" name="csrf" value="{csrf}"><input type="hidden" name="id" value="{id}">
                <input type="hidden" name="rev" value="{rev}">
                <p>{more}</p><p><a href="/api/slack/install">{again}</a></p>
                <p>{w1}</p>
                <button name="action" value="disconnect">{w2}</button></form>"#,
                more = words::again_why(), again = words::connect_again(),
                w0 = t!("settings.workspace"), w1 = t!("settings.disconnecting_revokes_the_bot"), w2 = t!("settings.disconnect_slack")));
        }
        let failed:Vec<(String,i64)>=sqlx::query_as("SELECT reason,count(*) FROM notification_outbox
            WHERE workspace_id=$1 AND status='parked' AND reason IS NOT NULL GROUP BY reason ORDER BY 2 DESC LIMIT 10")
            .bind(p.workspace).fetch_all(&mut *tx).await.map_err(db)?;
        for (reason, count) in failed {
            body.push_str(&format!(
                "<p>{w0}</p>",
                w0 = t!(
                    "settings.undelivered",
                    count = count,
                    reason = html::esc(&reason)
                )
            ));
        }
    }
    Ok(html::below(t!("html.back_to_inbox"), "Slack", &body))
}

/// What everybody may know: which channel belongs to which project, since when and by whom.
async fn channels(
    tx: &mut Tx<'_>,
    ws: Id,
    csrf: &str,
    admin: bool,
    connected: bool,
) -> Result<String, ErrorCode> {
    let ties = sqlx::query(
        "SELECT s.id,s.name,p.name AS project,a.name AS person,to_char(s.created_at,'YYYY-MM-DD') AS since
         FROM slack_channels s JOIN projects p ON p.workspace_id=s.workspace_id AND p.id=s.project_id
         JOIN actors a ON a.workspace_id=s.workspace_id AND a.id=s.creator_id
         WHERE s.workspace_id=$1 ORDER BY lower(p.name),lower(s.name),s.id",
    )
    .bind(ws)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    if ties.is_empty() && !connected {
        return Ok(String::new());
    }
    let mut page = format!("<h2>{}</h2>", words::channels());
    if ties.is_empty() {
        page += &format!("<p>{}</p>", words::no_channels());
    }
    for tie in ties {
        let line = words::since(
            Some(tie.get("name")).filter(|n| *n != super::channels::UNNAMED),
            tie.get("project"),
            tie.get("since"),
            tie.get("person"),
        );
        page += &format!("<form method=\"post\"><p>{}", html::esc(&line));
        if admin {
            page += &format!(
                r#"</p><input type="hidden" name="csrf" value="{csrf}"><input type="hidden" name="id" value="{}">
                <button name="action" value="stop">{}</button></form>"#,
                tie.get::<Id, _>("id"),
                words::stop()
            );
        } else {
            page += "</p></form>";
        }
    }
    Ok(page)
}

#[derive(serde::Deserialize)]
struct Form {
    csrf: String,
    action: String,
    muted: Option<String>,
    /// No quiet hours, whatever the times say.
    always: Option<String>,
    start: Option<String>,
    end: Option<String>,
    zone: Option<String>,
    id: Option<Id>,
    rev: Option<i64>,
}
pub(crate) async fn save(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    let p = caller.principal;
    let f: Form = fields(&parts.headers, &body).await?;
    if caller.via != auth::Via::Cookie
        || !caller.human
        || !html::csrf_valid(&app, &p.connection.to_string(), "/slack", &f.csrf)
    {
        return Err(Forbidden.into());
    }
    // The other two only take away.
    if !matches!(&*f.action, "disconnect" | "stop") {
        crate::gate::person(&app, &caller).await?;
    }
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    match f.action.as_str() {
        "disconnect" if caller.admin => {
            let id = f.id.ok_or(InvalidInput)?;
            let rev = f.rev.ok_or(InvalidInput)?;
            let row=sqlx::query("SELECT * FROM connectors WHERE workspace_id=$1 AND id=$2 AND rev=$3 AND enabled AND slack_bot IS NOT NULL")
                .bind(p.workspace).bind(id).bind(rev).fetch_optional(&mut *tx).await.map_err(db)?.ok_or(StaleRevision)?;
            drop(tx);
            let bot = token(app.core.root.as_ref().ok_or(Unavailable)?, &row)?;
            match app.slack.call(&bot, "auth.revoke", json!({})).await {
                Ok(v) if v["revoked"] == true => {}
                Err(Failure::Revoked) => {}
                _ => return Err(Unavailable.into()),
            }
            disconnect(&app, p.workspace, id, rev, "disconnected", Some(p)).await?;
        }
        "stop" if caller.admin => {
            drop(tx);
            super::channels::end_here(&app, p, f.id.ok_or(InvalidInput)?).await?;
        }
        "save" => {
            let parse = |s: Option<String>| {
                chrono::NaiveTime::parse_from_str(&s.ok_or(InvalidInput)?, "%H:%M")
                    .map_err(|_| InvalidInput)
            };
            let (mut start, mut end) = (parse(f.start)?, parse(f.end)?);
            if f.always.is_some() {
                (start, end) = (chrono::NaiveTime::MIN, chrono::NaiveTime::MIN);
            }
            let changed=sqlx::query("UPDATE actors SET slack_muted=$3,slack_start=$4,slack_end=$5,slack_zone=$6
                WHERE workspace_id=$1 AND id=$2 AND EXISTS(SELECT FROM pg_timezone_names WHERE name=$6)")
                .bind(p.workspace).bind(p.actor).bind(f.muted.is_some()).bind(start).bind(end)
                .bind(f.zone.ok_or(InvalidInput)?).execute(&mut *tx).await.map_err(db)?.rows_affected();
            if changed != 1 {
                return Err(InvalidInput.into());
            }
            sqlx::query("UPDATE notification_outbox SET available_at=now() WHERE workspace_id=$1 AND recipient=$2
                AND status='pending' AND reason='quiet_hours'").bind(p.workspace).bind(p.actor).execute(&mut *tx).await.map_err(db)?;
            tx.commit().await.map_err(db)?;
        }
        _ => return Err(Forbidden.into()),
    }
    Ok(html::redirect("/slack"))
}
