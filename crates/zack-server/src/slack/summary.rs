//! Group a backlog for one recipient. Fresh notices, edits and posts with
//! unknown outcomes stay independent. The group has one lease and marker.
use super::*;

pub(super) async fn group(tx: &mut Tx<'_>, j: &Job, morning: bool) -> Result<bool, ErrorCode> {
    if j.batch {
        sqlx::query("UPDATE notification_outbox SET lease=$3,claim_until=now()+interval '60 seconds',
            attempts=attempts+1 WHERE workspace_id=$1 AND slack_batch=$2 AND id<>$2 AND status='claimed'")
            .bind(j.ws).bind(j.id).bind(j.lease).execute(&mut **tx).await.map_err(db)?;
        return Ok(true);
    }
    // A linked question may later require a personal privacy edit. Keep its
    // own receipt even if many other questions are waiting after an outage.
    let decisions = j.event == "request.opened";
    if decisions && !sqlx::query_scalar::<_,bool>(
        "SELECT EXISTS(SELECT FROM requests WHERE workspace_id=$1 AND id=$2 AND kind='ask' AND issue_id IS NULL)")
        .bind(j.ws).bind(j.item.strip_prefix("request:").and_then(|id| id.parse::<Id>().ok()))
        .fetch_one(&mut **tx).await.map_err(db)? {
        return Ok(false);
    }
    let ids:Vec<Id>=sqlx::query_scalar(
        "WITH first_per_item AS (
            SELECT DISTINCT ON (item) item,id,status,available_at,slack_batch,uncertain,template_args,reason,attempts,created_at
            FROM notification_outbox WHERE workspace_id=$1 AND connector_id=$2 AND recipient=$3
              AND status IN ('pending','claimed') ORDER BY item,commit_seq,id)
         SELECT id FROM first_per_item WHERE status='pending'
          AND (available_at<=now() OR ($5 AND reason='quiet_hours'))
          AND slack_batch IS NULL AND NOT uncertain
          AND template_args->>'event'<>'edit'
          AND (template_args->>'event'='request.opened')=$6
          AND (NOT $6 OR (reason IS DISTINCT FROM 'quiet_hours' AND EXISTS(
              SELECT FROM requests r WHERE r.workspace_id=$1 AND r.id=split_part(item,':',2)::uuid
              AND r.kind='ask' AND r.issue_id IS NULL)))
          AND (reason='quiet_hours' OR attempts>0 OR created_at<=now()-interval '5 minutes'
               OR ($4 AND template_args->>'event'='issue.assigned'))")
        .bind(j.ws).bind(j.connector).bind(j.person).bind(j.event=="issue.assigned").bind(morning).bind(decisions).fetch_all(&mut **tx).await.map_err(db)?;
    // A due quiet-hours row releases the whole recipient's deferred work.
    // The local schedule is checked again before sending. Even a pair
    // should wake someone only once. Questions keep their own buttons.
    if ids.is_empty() || (!morning && ids.len() < 2) {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE notification_outbox SET slack_batch=$2,lease=$3,status='claimed',
        claim_until=now()+interval '60 seconds',attempts=attempts+CASE WHEN id=$2 THEN 0 ELSE 1 END
        WHERE workspace_id=$1 AND (id=$2 OR id=ANY($4))",
    )
    .bind(j.ws)
    .bind(j.id)
    .bind(j.lease)
    .bind(ids)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(true)
}

// Keep an ambiguous post together until history resolves it. Before the
// post, release the rows on retry so quiet hours and undo still work.
pub(super) async fn finish(tx: &mut Tx<'_>, j: &Job) -> Result<(), ErrorCode> {
    sqlx::query("UPDATE notification_outbox member SET lease=NULL,
        status=CASE WHEN leader.status='pending' AND leader.uncertain THEN 'claimed' ELSE leader.status END,
        claim_until=CASE WHEN leader.status='pending' AND leader.uncertain THEN leader.available_at END,
        slack_batch=CASE WHEN leader.status='pending' AND NOT leader.uncertain THEN NULL ELSE leader.id END,
        available_at=leader.available_at,
        reason=CASE WHEN leader.status='sent' THEN 'summarized' ELSE leader.reason END
        FROM notification_outbox leader WHERE leader.workspace_id=$1 AND leader.id=$2
         AND member.workspace_id=$1 AND member.slack_batch=$2 AND (member.id=$2 OR member.lease=$3)")
        .bind(j.ws).bind(j.id).bind(j.lease).execute(&mut **tx).await.map_err(db)?;
    Ok(())
}

pub(super) async fn render(
    app: &App,
    tx: &mut Tx<'_>,
    j: &Job,
    refresh: Option<Id>,
) -> Result<Value, Failure> {
    // Only unlinked questions can contribute text. A group never contains
    // a title that a later privacy change would have to redact.
    let row=sqlx::query(
        "WITH members AS (
           SELECT o.id,o.item,o.template_args->>'event' AS event,o.created_at,
                  split_part(a.name,' ',1) AS author
           FROM notification_outbox o JOIN audit_events e ON e.workspace_id=o.workspace_id AND e.id=o.event_id
           JOIN actors a ON a.workspace_id=e.workspace_id AND a.id=e.actor_id
           WHERE o.workspace_id=$1 AND o.slack_batch=$2 AND o.recipient=$4
             AND ((o.lease=$3 AND o.status='claimed') OR ($5 AND o.status='sent'))
         ), live AS (
           SELECT m.*,r.deadline,(r.issue_id IS NULL AND r.kind='ask' AND m.event='request.opened') AS actionable
           FROM members m JOIN requests r ON r.workspace_id=$1
             AND m.item LIKE 'request:%' AND r.id=split_part(m.item,':',2)::uuid
           LEFT JOIN issues i ON i.workspace_id=r.workspace_id AND i.id=r.issue_id
           LEFT JOIN actors creator ON creator.workspace_id=i.workspace_id AND creator.id=i.creator_id
           LEFT JOIN actors c ON c.workspace_id=$1 AND c.id=r.claimed_by
           WHERE r.archived_at IS NULL AND (r.issue_id IS NULL OR (i.archived_at IS NULL AND
                (i.scope='workspace' OR coalesce(creator.owner_id,creator.id)=$4))) AND (
             (m.event='request.opened' AND (
                (r.kind='ask' AND r.state='fallback' AND r.target_id=$4)
                OR ((r.deadline IS NULL OR r.deadline>now()) AND (
                   (r.kind IN ('ask','key','takeover') AND r.state='pending' AND r.target_id=$4)
                   OR (r.kind='handoff' AND r.state='pending_release' AND coalesce(c.owner_id,c.id)=$4)))))
             OR (m.event='request.answered' AND r.requester_id=$4 AND r.state IN ('answered','delivered')
                   AND m.created_at>now()-interval '24 hours'))
           UNION ALL
           SELECT m.*,NULL,false FROM members m JOIN issues i ON i.workspace_id=$1
             AND m.item LIKE 'issue:%' AND i.id=split_part(m.item,':',2)::uuid
           WHERE i.archived_at IS NULL AND i.scope='workspace' AND m.created_at>now()-interval '24 hours'
             AND ((m.event='issue.assigned' AND i.assignee_id=$4 AND i.status NOT IN ('done','canceled'))
               OR (m.event='issue.done' AND i.status='done'))
         )
         SELECT count(*) FILTER(WHERE event='request.opened') AS decisions,
            count(*) FILTER(WHERE event<>'request.opened') AS updates,
            (array_agg(live.id ORDER BY deadline,live.id) FILTER(WHERE actionable))[1] AS next_id,
            (array_agg(item ORDER BY deadline,live.id) FILTER(WHERE actionable))[1] AS next_item,
            (array_agg(DISTINCT author ORDER BY author) FILTER(WHERE event='issue.assigned'))[1:3] AS assigned,
            (array_agg(DISTINCT author ORDER BY author) FILTER(WHERE event='issue.done'))[1:3] AS completed,
            (array_agg(DISTINCT author ORDER BY author) FILTER(WHERE event='request.answered'))[1:3] AS answered,
            to_char((min(deadline) FILTER(WHERE event='request.opened' AND deadline>now())) AT TIME ZONE a.slack_zone,
                    'YYYY-MM-DD HH24:MI')||' '||a.slack_zone AS due
         FROM actors a LEFT JOIN live ON true WHERE a.workspace_id=$1 AND a.id=$4 GROUP BY a.slack_zone")
         .bind(j.ws).bind(refresh.unwrap_or(j.id)).bind(j.lease).bind(j.person).bind(refresh.is_some()).fetch_one(&mut **tx).await?;
    let decisions = row.get::<i64, _>("decisions");
    let updates = row.get::<i64, _>("updates");
    let mut parts = vec![];
    if decisions + updates == 0 {
        if refresh.is_none() {
            return Err(Skip("superseded"));
        }
        parts.push("Nothing left to review.".to_owned());
    }
    match decisions {
        0 => (),
        1 => parts.push("1 open decision".into()),
        _ => parts.push(format!("{decisions} open decisions")),
    }
    match updates {
        0 => (),
        1 => parts.push("1 work update".into()),
        _ => parts.push(format!("{updates} work updates")),
    }
    if let Some(when) = row.get::<Option<String>, _>("due") {
        parts.push(format!("Next deadline · {when}"));
    }
    for (field, label) in [
        ("assigned", "Assigned by"),
        ("completed", "Completed by"),
        ("answered", "Answered by"),
    ] {
        if let Some(names) = row.get::<Option<Vec<String>>, _>(field) {
            parts.push(format!("{label} {}", names.join(", ")));
        }
    }
    let text = parts.join(" · ");
    let mut message = card(app, j, &text, "", &text, vec![]);
    if let Some(id) = row.get::<Option<Id>, _>("next_id") {
        // Keep the summary marker for crash recovery. Sign buttons with the
        // actual member id, so an old tap cannot answer the next question.
        let question = Job {
            id,
            item: row.get("next_item"),
            batch: false,
            tap_failed: j.tap_failed && j.item == row.get::<&str, _>("next_item"),
            ..j.clone()
        };
        match super::render(app, tx, &question, false).await {
            Ok(mut next) => {
                message["blocks"][1]["elements"][0]["text"]["text"] = json!("Review all in Zack");
                let blocks = message["blocks"].as_array_mut().unwrap();
                let content = next["blocks"].as_array_mut().unwrap();
                content[0].as_object_mut().unwrap().remove("block_id");
                blocks.append(content);
            }
            Err(Skip(_)) => (),
            Err(err) => return Err(err),
        }
    }
    Ok(message)
}
