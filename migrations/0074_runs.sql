SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Each time an agent begins an issue is one run, and how it left it is part of the same row: with which
-- commit or with its notes only. Whoever comes next starts from there, and says when it has arrived.
CREATE TABLE runs (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    issue_id uuid NOT NULL,
    actor_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    -- Its place in the history of the issue.
    seq bigint NOT NULL,
    UNIQUE (workspace_id,issue_id,seq),
    -- How the computer calls it. It is older than the answer that says it was the first.
    claim text,
    -- The run whose files it starts with.
    source_id uuid,
    begun_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- Its agent is at work with them.
    arrived_at timestamptz,
    left_at timestamptz,
    -- Who gave it to somebody else, all its files, and whether its last words are written.
    given_by uuid,
    commit text CHECK (commit ~ '^[0-9a-f]{40,64}$'),
    noted boolean NOT NULL DEFAULT false,
    CHECK (left_at IS NOT NULL OR commit IS NULL AND given_by IS NULL AND NOT noted),
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id),
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,connection_id) REFERENCES connections(workspace_id,id),
    FOREIGN KEY (workspace_id,source_id) REFERENCES runs(workspace_id,id),
    FOREIGN KEY (workspace_id,given_by) REFERENCES actors(workspace_id,id)
);
-- An older one takes only what nobody handed over.
ALTER TABLE connections ADD COLUMN hands_over boolean NOT NULL DEFAULT false;

-- What is open now was begun before this.
ALTER TABLE issues NO FORCE ROW LEVEL SECURITY;
ALTER TABLE actors NO FORCE ROW LEVEL SECURITY;
ALTER TABLE audit_events NO FORCE ROW LEVEL SECURITY;
INSERT INTO runs(workspace_id,issue_id,actor_id,connection_id,seq,begun_at,arrived_at)
SELECT i.workspace_id,i.id,e.actor_id,e.connection_id,e.sync_seq,e.created_at,e.created_at
FROM issues i JOIN LATERAL (
    SELECT e.actor_id,e.connection_id,e.sync_seq,e.created_at FROM audit_events e
    JOIN actors a ON a.workspace_id=e.workspace_id AND a.id=e.actor_id AND a.kind='agent'
    WHERE e.workspace_id=i.workspace_id AND e.subjects[1]='issue:'||i.id AND e.connection_id IS NOT NULL
      AND e.safe_changes @> '[{"field":"status","after":"in_progress"}]'::jsonb
    ORDER BY e.sync_seq DESC LIMIT 1) e ON true
WHERE i.status IN ('todo','in_progress','in_review');
ALTER TABLE audit_events FORCE ROW LEVEL SECURITY;
ALTER TABLE actors FORCE ROW LEVEL SECURITY;
ALTER TABLE issues FORCE ROW LEVEL SECURITY;

DO $$
BEGIN
    ALTER TABLE runs ENABLE ROW LEVEL SECURITY;
    ALTER TABLE runs FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON runs USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON runs TO zack_runtime;
    END IF;
END $$;
