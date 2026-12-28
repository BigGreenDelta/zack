WITH queue AS MATERIALIZED (
  SELECT id,workspace_id,connector_id,recipient,template_args,uncertain,
         slack_batch,status,available_at,claim_until,attempts,created_at,
    row_number() OVER item_order AS position,
    count(*) FILTER (WHERE status='claimed' OR uncertain) OVER item_order AS barriers,
    bool_or(status='pending' AND template_args->>'event'='issue.assigned'
      AND attempts=0 AND available_at>now() AND reason IS NULL) OVER person AS burst,
    bool_or(status='claimed' AND claim_until>now() AND template_args->>'event'='edit') OVER person AS editing
  FROM notification_outbox o WHERE workspace_id=$1 AND status IN ('pending','claimed') AND item IS NOT NULL
  WINDOW person AS (PARTITION BY workspace_id,connector_id,recipient),
    item_order AS (PARTITION BY workspace_id,connector_id,recipient,item ORDER BY commit_seq,id ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING)
), candidate AS (
  SELECT o.id FROM queue o JOIN workspaces w ON w.id=o.workspace_id
  WHERE w.slack_active AND (o.recipient=ANY($2) OR o.template_args ? 'redact' OR o.uncertain)
  AND (o.slack_batch IS NULL OR o.slack_batch=o.id)
  AND NOT EXISTS(SELECT FROM connectors c WHERE c.workspace_id=$1 AND c.id=o.connector_id AND c.slack_retry_at>now())
  AND ((o.status='pending' AND o.available_at<=now()) OR (o.status='claimed' AND o.claim_until<=now()))
  AND (o.template_args->>'event'<>'issue.assigned' OR o.attempts>0 OR o.created_at<=now()-interval '30 seconds' OR NOT o.burst)
  AND (o.position=1 OR (o.template_args ? 'redact' AND o.barriers=0))
  AND (o.template_args->>'event'<>'edit' OR o.template_args ? 'redact' OR NOT o.editing)
  ORDER BY (o.template_args ? 'redact') DESC,o.uncertain DESC,o.available_at,o.id
  LIMIT 1 FOR UPDATE OF w SKIP LOCKED)
UPDATE notification_outbox o SET status='claimed',lease=gen_random_uuid(),
claim_until=now()+interval '60 seconds',attempts=attempts+1 FROM candidate c
WHERE o.workspace_id=$1 AND o.id=c.id
  AND ((o.status='pending' AND o.available_at<=now()) OR (o.status='claimed' AND o.claim_until<=now()))
  AND (o.slack_batch IS NULL OR o.slack_batch=o.id)
RETURNING o.*,
   CASE WHEN o.reason='quiet_hours' THEN o.template_args->>'event'<>'request.opened'
        ELSE o.attempts>1 OR o.created_at<=now()-interval '5 minutes' END AS delayed,
   (extract(epoch from coalesce(post_started_at,o.created_at))-300)::text AS oldest,
   o.created_at<=now()-interval '24 hours' AND o.template_args->>'event' IS DISTINCT FROM 'edit'
   AND NOT EXISTS(SELECT FROM requests r WHERE r.workspace_id=$1 AND o.item LIKE 'request:%' AND r.id=split_part(o.item,':',2)::uuid
     AND r.archived_at IS NULL AND (r.state='fallback' OR (r.state IN ('pending','pending_release')
        AND (r.deadline IS NULL OR r.deadline>now())))) AS expired
