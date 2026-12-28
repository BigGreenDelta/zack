SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- Browsers in which a person switched notifications on. `seen` is how far the log was read
-- for them, so nothing else has to queue. `told_at` is the
-- last message that was no test. The endpoint and both keys come from the browser.
CREATE TABLE push_devices (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    actor_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,connection_id,actor_id)
        REFERENCES connections(workspace_id,id,actor_id) ON DELETE CASCADE,
    endpoint text NOT NULL CHECK (length(endpoint)<=1000),
    public_key bytea NOT NULL CHECK (octet_length(public_key)=65),
    secret bytea NOT NULL CHECK (octet_length(secret)=16),
    seen bigint NOT NULL CHECK (seen>=0),
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts>=0),
    due_at timestamptz NOT NULL DEFAULT now(),
    reached_at timestamptz,
    told_at timestamptz,
    failed_at timestamptz,
    UNIQUE (workspace_id,connection_id),
    UNIQUE (workspace_id,endpoint)
);
ALTER TABLE push_devices ENABLE ROW LEVEL SECURITY;
ALTER TABLE push_devices FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON push_devices
    USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace());
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON push_devices TO zack_runtime;
    END IF;
END $$;
-- The key pair Zack identifies itself with to the push services, sealed with the deployment root.
ALTER TABLE workspaces ADD COLUMN push_key bytea;
-- When somebody last used this installation of the app. Phones stay quiet for a moment after it.
ALTER TABLE connections ADD COLUMN used_at timestamptz;
