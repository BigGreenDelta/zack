SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';

-- That somebody outside showed one of us their screen. Never what was on it: the pictures pass through
-- the memory of the server and are gone. An invitation that nobody used leaves no row.
CREATE TABLE visits (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL,
    -- When the person outside pressed Share.
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    -- Who looked.
    actor_id uuid NOT NULL,
    contact_id uuid,
    -- Whether the person outside let an agent look as well, at any moment.
    agents boolean NOT NULL DEFAULT false,
    ended_at timestamptz,
    ended_by text CHECK (ended_by IN ('customer','helper','time','lost','blank','server')),
    CHECK ((ended_at IS NULL) = (ended_by IS NULL)),
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,contact_id) REFERENCES contacts(workspace_id,id)
);

-- How this team calls itself towards people outside. Asked for once, on the page that makes a link.
ALTER TABLE workspaces ADD COLUMN company text;

CREATE INDEX visits_by_person ON visits(workspace_id,actor_id,created_at DESC);
CREATE INDEX visits_by_contact ON visits(workspace_id,contact_id) WHERE contact_id IS NOT NULL;

DO $$
BEGIN
    ALTER TABLE visits ENABLE ROW LEVEL SECURITY;
    ALTER TABLE visits FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON visits USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON visits TO zack_runtime;
    END IF;
END $$;
