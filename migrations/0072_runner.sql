SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Work that starts by itself. Three things have to be on, and all of them are off until a person says
-- yes in the browser: the project, the computer, and the folder in which that computer has the project.
ALTER TABLE projects ADD COLUMN starts_work boolean NOT NULL DEFAULT false;
ALTER TABLE connections ADD COLUMN starts_work boolean NOT NULL DEFAULT false;

CREATE TABLE work_folders (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    connection_id uuid NOT NULL,
    project_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,connection_id,project_id),
    -- Who said yes.
    creator_id uuid NOT NULL,
    folder text NOT NULL CHECK (folder LIKE '/%' AND length(folder) <= 1024),
    FOREIGN KEY (workspace_id,connection_id) REFERENCES connections(workspace_id,id),
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    FOREIGN KEY (workspace_id,creator_id) REFERENCES actors(workspace_id,id)
);
CREATE INDEX work_folders_by_project ON work_folders(workspace_id,project_id);

-- Whether a person gave an issue to its agent is in its history. Keep that lookup proportional to the
-- history of one issue, even under forced RLS.
CREATE INDEX audit_by_subject ON audit_events(workspace_id,(subjects[1]),sync_seq DESC);

DO $$
BEGIN
    ALTER TABLE work_folders ENABLE ROW LEVEL SECURITY;
    ALTER TABLE work_folders FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON work_folders USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON work_folders TO zack_runtime;
    END IF;
END $$;
