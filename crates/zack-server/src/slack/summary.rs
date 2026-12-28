//! Group a backlog for one recipient. Fresh notices, edits and posts with
//! unknown outcomes stay independent. The group has one lease and marker.
use super::*;

pub(super) async fn group(tx: &mut Tx<'_>, j: &Job) -> Result<bool, ErrorCode> {
    if j.batch {
        sqlx::query("UPDATE notification_outbox SET lease=$3,claim_until=now()+interval '60 seconds',
            attempts=attempts+1 WHERE workspace_id=$1 AND slack_batch=$2 AND id<>$2 AND status='claimed'")
            .bind(j.ws).bind(j.id).bind(j.lease).execute(&mut **tx).await.map_err(db)?;
        return Ok(true);
    }
    let ids:Vec<Id>=sqlx::query_scalar(
        "SELECT o.id FROM notification_outbox o WHERE o.workspace_id=$1 AND o.connector_id=$2 AND o.recipient=$3
          AND o.status='pending' AND o.available_at<=now() AND o.slack_batch IS NULL AND NOT o.uncertain
          AND o.template_args->>'event'<>'edit' AND o.reason IS DISTINCT FROM 'quiet_hours'
          AND (o.attempts>0 OR o.created_at<=now()-interval '5 minutes'
               OR ($4 AND o.template_args->>'event'='issue.assigned'))
          AND NOT EXISTS(SELECT FROM notification_outbox p WHERE p.workspace_id=o.workspace_id
             AND p.connector_id=o.connector_id AND p.recipient=o.recipient AND p.item=o.item
             AND p.status IN ('pending','claimed') AND (p.commit_seq,p.id)<(o.commit_seq,o.id))
          ORDER BY o.id FOR UPDATE OF o SKIP LOCKED")
        .bind(j.ws).bind(j.connector).bind(j.person).bind(j.event=="issue.assigned").fetch_all(&mut **tx).await.map_err(db)?;
    if ids.len() < 2 {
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
    // Check state at send time. No titles, question text or answer buttons
    // belong in a summary that survives changes to the individual items.
    let (decisions,updates,deadline):(i64,i64,Option<String>)=sqlx::query_as(
        "WITH members AS (
           SELECT item,template_args->>'event' AS event,created_at FROM notification_outbox
           WHERE workspace_id=$1 AND slack_batch=$2 AND recipient=$4
             AND ((lease=$3 AND status='claimed') OR ($5 AND status='sent'))
         ), live AS (
           SELECT m.event,r.deadline FROM members m JOIN requests r ON r.workspace_id=$1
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
           SELECT m.event,NULL FROM members m JOIN issues i ON i.workspace_id=$1
             AND m.item LIKE 'issue:%' AND i.id=split_part(m.item,':',2)::uuid
           WHERE i.archived_at IS NULL AND i.scope='workspace' AND m.created_at>now()-interval '24 hours'
             AND ((m.event='issue.assigned' AND i.assignee_id=$4 AND i.status NOT IN ('done','canceled'))
               OR (m.event='issue.done' AND i.status='done'))
         )
         SELECT count(*) FILTER(WHERE event='request.opened'),count(*) FILTER(WHERE event<>'request.opened'),
            to_char((min(deadline) FILTER(WHERE event='request.opened' AND deadline>now())) AT TIME ZONE a.slack_zone,
                    'YYYY-MM-DD HH24:MI')||' '||a.slack_zone
         FROM actors a LEFT JOIN live ON true WHERE a.workspace_id=$1 AND a.id=$4 GROUP BY a.slack_zone")
         .bind(j.ws).bind(refresh.unwrap_or(j.id)).bind(j.lease).bind(j.person).bind(refresh.is_some()).fetch_one(&mut **tx).await?;
    let mut parts = vec![];
    if decisions + updates == 0 {
        if refresh.is_none() {
            return Err(Skip("superseded"));
        }
        parts.push("Nothing left to review.".to_owned());
    }
    if decisions > 0 {
        parts.push(format!(
            "{decisions} open decision{}",
            if decisions == 1 { "" } else { "s" }
        ));
    }
    if updates > 0 {
        parts.push(format!(
            "{updates} work update{}",
            if updates == 1 { "" } else { "s" }
        ));
    }
    if let Some(when) = deadline {
        parts.push(format!("Next deadline · {when}"));
    }
    let text = parts.join(" · ");
    Ok(card(app, j, &text, "", &text, vec![]))
}
