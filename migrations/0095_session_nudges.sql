SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- What a person says to a session of their own agent that went quiet: how far is it, or stop. The
-- listener on its computer takes it away within half a minute. At most one per session, the last word.
CREATE TABLE session_nudges (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    -- The row of the session.
    session_row uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,session_row),
    actor_id uuid NOT NULL,
    nudge text NOT NULL CHECK (nudge IN ('ask','stop')),
    FOREIGN KEY (workspace_id,session_row) REFERENCES agent_sessions(workspace_id,id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id)
);

DO $$
BEGIN
    ALTER TABLE session_nudges ENABLE ROW LEVEL SECURITY;
    ALTER TABLE session_nudges FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON session_nudges USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON session_nudges TO zack_runtime;
    END IF;
END $$;
