SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- Folders that lie elsewhere: in Google Drive, behind a shared link, or on a computer. Zack keeps the
-- name that its owner wrote and where it is, never what is in it. Who may read it stands in `passes`.
CREATE TABLE shelves (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    owner_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 80 AND name !~ '[[:cntrl:]]'),
    kind text NOT NULL CHECK (kind IN ('drive','link','computer')),
    -- The id of the folder at Google, or its path on the computer.
    place text NOT NULL CHECK (length(place) BETWEEN 1 AND 1024),
    -- The installation that reads it there.
    connection_id uuid,
    CHECK ((kind='computer') = (connection_id IS NOT NULL)),
    FOREIGN KEY (workspace_id,connection_id) REFERENCES connections(workspace_id,id),
    -- Meetings that appear in it become pages: in this project, or for the owner alone.
    meetings text CHECK (meetings IN ('project','me')),
    project_id uuid,
    CHECK ((meetings IS NOT DISTINCT FROM 'project') = (project_id IS NOT NULL)),
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    -- Files from before this are left alone.
    meetings_since timestamptz,
    CHECK ((meetings IS NULL) = (meetings_since IS NULL)),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    closed_at timestamptz
);
CREATE UNIQUE INDEX shelves_name ON shelves(workspace_id,owner_id,lower(name)) WHERE closed_at IS NULL;
-- Who read which file. When stands in `pass_uses`. Never what was in it.
CREATE TABLE file_reads (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    use_id uuid NOT NULL,
    PRIMARY KEY (workspace_id,use_id),
    FOREIGN KEY (workspace_id,use_id) REFERENCES pass_uses(workspace_id,id),
    shelf_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,shelf_id) REFERENCES shelves(workspace_id,id),
    file text NOT NULL CHECK (length(file) <= 1024),
    name text NOT NULL CHECK (length(name) <= 300)
);
CREATE INDEX file_reads_shelf ON file_reads(workspace_id,shelf_id);
-- The page that a meeting became, and the files it was made of.
CREATE TABLE shelf_meetings (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    shelf_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,shelf_id) REFERENCES shelves(workspace_id,id),
    meeting text NOT NULL CHECK (length(meeting) <= 300),
    PRIMARY KEY (workspace_id,shelf_id,meeting),
    page_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,page_id) REFERENCES pages(workspace_id,id),
    -- As long as the page still has this revision, nobody else has written in it.
    page_rev bigint NOT NULL,
    files text[] NOT NULL
);
DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['shelves','file_reads','shelf_meetings'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace())
            WITH CHECK (workspace_id=zack_current_workspace())',t);
    END LOOP;
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT,INSERT,UPDATE (name,meetings,project_id,meetings_since,closed_at) ON shelves TO zack_runtime;
        GRANT SELECT,INSERT ON file_reads TO zack_runtime;
        GRANT SELECT,INSERT,UPDATE ON shelf_meetings TO zack_runtime;
    END IF;
END $$;
