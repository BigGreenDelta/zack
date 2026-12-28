-- The original rows stay together until the shared post is reconciled.
-- Only the row whose id equals slack_batch may contact Slack.
ALTER TABLE notification_outbox ADD COLUMN slack_batch uuid;
CREATE INDEX slack_batch_members ON notification_outbox(workspace_id,slack_batch)
    WHERE slack_batch IS NOT NULL;
