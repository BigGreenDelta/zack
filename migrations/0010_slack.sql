-- A workspace installation is separate from project channel bindings. Only
-- the Slack installer can write its handle, never connector.save.
ALTER TABLE connectors
    ADD COLUMN slack_epoch bigint,
    ADD COLUMN slack_envelope bytea[],
    ADD COLUMN slack_env_digest bytea,
    ADD COLUMN slack_bot text,
    ADD CONSTRAINT slack_install CHECK (slack_bot IS NULL OR
      (provider='slack' AND credential_handle='slack-dm' AND
       (NOT enabled OR (slack_epoch IS NOT NULL AND slack_envelope IS NOT NULL))));
CREATE UNIQUE INDEX slack_team ON connectors(workspace_id)
    WHERE slack_bot IS NOT NULL AND archived_at IS NULL;
ALTER TABLE actors
    ADD COLUMN slack_muted boolean NOT NULL DEFAULT false,
    ADD COLUMN slack_start time NOT NULL DEFAULT '00:00',
    ADD COLUMN slack_end time NOT NULL DEFAULT '00:00',
    ADD COLUMN slack_zone text NOT NULL DEFAULT 'UTC';
ALTER TABLE workspaces ADD COLUMN slack_active boolean NOT NULL DEFAULT false;
ALTER TABLE notification_outbox
    DROP CONSTRAINT notification_outbox_status_check,
    ADD CHECK (status IN ('pending','claimed','sent','failed','parked','canceled','skipped')),
    ADD COLUMN reason text,
    ADD COLUMN recipient uuid,
    ADD COLUMN item text,
    ADD COLUMN commit_seq bigint,
    ADD COLUMN lease uuid,
    ADD COLUMN dm text,
    ADD COLUMN uncertain boolean NOT NULL DEFAULT false,
    ADD FOREIGN KEY (workspace_id,recipient) REFERENCES actors(workspace_id,id);
CREATE INDEX slack_item ON notification_outbox(workspace_id,connector_id,item,recipient,commit_seq);
