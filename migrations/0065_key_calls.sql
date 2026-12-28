SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- Checked here, because 0064 still holds its lock on the table.
ALTER TABLE secret_versions VALIDATE CONSTRAINT secret_versions_use_pair;
-- Every request Zack makes with a key. Never its path, query, headers or body.
CREATE TABLE key_calls (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    actor_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,connection_id,actor_id) REFERENCES connections(workspace_id,id,actor_id),
    lease_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,lease_id) REFERENCES key_leases(workspace_id,id),
    key_ref text NOT NULL,
    key_version bigint NOT NULL CHECK (key_version > 0),
    host text NOT NULL,
    method text NOT NULL CHECK (method ~ '^[A-Z]{3,7}$'),
    idempotency_key text NOT NULL CHECK (idempotency_key ~ '^[ -~]{16,128}$'),
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- Empty when no answer arrived. The service may have acted all the same.
    -- squawk-ignore prefer-bigint-over-smallint -- an HTTP status has three digits
    status smallint CHECK (status BETWEEN 100 AND 999),
    answered_at timestamptz,
    -- A second try with the same key must not reach the service again.
    UNIQUE (workspace_id,connection_id,idempotency_key)
);
CREATE INDEX key_calls_lease ON key_calls(workspace_id,lease_id,started_at DESC);
ALTER TABLE key_calls ENABLE ROW LEVEL SECURITY;
ALTER TABLE key_calls FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON key_calls
    USING (workspace_id=zack_current_workspace())
    WITH CHECK (workspace_id=zack_current_workspace());
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT,INSERT,UPDATE (status,answered_at) ON key_calls TO zack_runtime;
    END IF;
END $$;
