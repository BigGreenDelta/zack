SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- The original rows stay together until the shared post is reconciled.
-- Only the row whose id equals slack_batch may contact Slack.
ALTER TABLE notification_outbox ADD COLUMN slack_batch uuid;
CREATE INDEX slack_batch_members ON notification_outbox(workspace_id,slack_batch)
    WHERE slack_batch IS NOT NULL;

-- Match the predecessor lookup even before autovacuum sees the backlog.
CREATE INDEX slack_pending_item
    ON notification_outbox(workspace_id,connector_id,recipient,item,commit_seq,id)
    WHERE status IN ('pending','claimed');
CREATE INDEX requests_by_issue ON requests(workspace_id,issue_id);
