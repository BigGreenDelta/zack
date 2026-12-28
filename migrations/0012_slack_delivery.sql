ALTER TABLE workspaces ADD COLUMN slack_people uuid[] NOT NULL DEFAULT '{}';
ALTER TABLE connectors ADD COLUMN slack_retry_at timestamptz;
ALTER TABLE notification_outbox
    ADD COLUMN post_started_at timestamptz,
    ADD COLUMN post_outcome text;
CREATE INDEX slack_retention ON notification_outbox(workspace_id,available_at)
    WHERE status IN ('skipped','canceled','sent');
CREATE INDEX slack_pending_answers ON connector_deliveries(workspace_id,received_at)
    WHERE state='pending' AND safe_payload->>'type'='answer';
ALTER TABLE actors ADD COLUMN slack_action_id uuid;
ALTER TABLE connector_deliveries ADD COLUMN slack_next_attempt timestamptz;
