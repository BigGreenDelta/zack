-- A receipt may outlive the installation and the delivery pilot. Remember
-- successful privacy edits so a restart only queues outstanding work.
ALTER TABLE notification_outbox ADD COLUMN slack_redacted boolean NOT NULL DEFAULT false;
CREATE UNIQUE INDEX slack_redaction_pending
    ON notification_outbox(workspace_id,connector_id,(template_args->>'redact'))
    WHERE status IN ('pending','claimed') AND template_args ? 'redact';
