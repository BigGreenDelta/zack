SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- What was said and done in the session of an agent while it had an issue, one row for each time it
-- began. The computer takes keys out before it sends anything. It goes 30 days after the issue was
-- closed or deleted.
CREATE TABLE talks (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    run_id uuid NOT NULL,
    PRIMARY KEY (workspace_id,run_id),
    steps jsonb NOT NULL CHECK (jsonb_typeof(steps) = 'array'),
    keys bigint NOT NULL CHECK (keys >= 0),
    -- The computer sent all that was said until the issue left. Otherwise it goes up to updated_at.
    whole boolean NOT NULL DEFAULT false,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (workspace_id,run_id) REFERENCES runs(workspace_id,id)
);
-- The question to the person of one agent whether another person may read what was said in these runs.
-- A later run has a question of its own. Only the server asks it.
CREATE TABLE talk_shares (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    run_id uuid NOT NULL,
    receiver_id uuid NOT NULL,
    PRIMARY KEY (workspace_id,run_id,receiver_id),
    request_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,run_id) REFERENCES runs(workspace_id,id),
    FOREIGN KEY (workspace_id,receiver_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,request_id) REFERENCES requests(workspace_id,id)
);
CREATE INDEX talk_shares_by_request ON talk_shares(workspace_id,request_id);
DO $$
DECLARE name text;
BEGIN
    FOREACH name IN ARRAY ARRAY['talks','talk_shares'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace())
            WITH CHECK (workspace_id=zack_current_workspace())', name);
        IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO zack_runtime', name);
        END IF;
    END LOOP;
END $$;
