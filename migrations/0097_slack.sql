SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- What was said about a project somewhere else: one dated line with a link to the place. The words stay
-- where they were said. No line is searched, and none reaches an agent that did not ask for it.
CREATE TABLE project_sources (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    project_id uuid NOT NULL,
    source text NOT NULL CHECK (source IN ('slack','google','mail','recording')),
    kind text NOT NULL CHECK (kind IN ('message','huddle','file','mail','call','page')),
    -- The name of the line at its source. Writing it again changes the line.
    external text NOT NULL CHECK (length(external) BETWEEN 1 AND 400),
    -- What somebody can turn off: a tied channel, a connected account, a folder. Its lines go with it.
    origin uuid,
    at timestamptz NOT NULL,
    author text CHECK (length(author) <= 160),
    title text NOT NULL CHECK (btrim(title) <> '' AND length(title) <= 300),
    link text CHECK (length(link) <= 2000),
    UNIQUE (workspace_id,project_id,source,external),
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id) ON DELETE CASCADE
);
CREATE INDEX project_sources_newest ON project_sources(workspace_id,project_id,at DESC,id DESC);
CREATE INDEX project_sources_by_origin ON project_sources(workspace_id,origin) WHERE origin IS NOT NULL;

-- What a file hangs on. It has no audience of its own: whoever may see the issue or the question may
-- fetch it. The bytes are in `files`.
CREATE TABLE attachments (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    file_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,file_id),
    issue_id uuid,
    request_id uuid,
    CHECK (num_nonnulls(issue_id,request_id) = 1),
    FOREIGN KEY (workspace_id,file_id) REFERENCES files(workspace_id,id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id,request_id) REFERENCES requests(workspace_id,id) ON DELETE CASCADE
);
CREATE INDEX attachments_by_issue ON attachments(workspace_id,issue_id,created_at) WHERE issue_id IS NOT NULL;
CREATE INDEX attachments_by_request ON attachments(workspace_id,request_id,created_at) WHERE request_id IS NOT NULL;

-- "This channel belongs to …". An owner says it in the channel, where everybody can read it.
CREATE TABLE slack_channels (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    connector_id uuid NOT NULL,
    project_id uuid NOT NULL,
    -- Who said it.
    creator_id uuid NOT NULL,
    channel text NOT NULL CHECK (length(channel) BETWEEN 1 AND 80),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 160),
    -- Where links into this channel begin.
    place text NOT NULL CHECK (place LIKE 'https://%' AND length(place) <= 400),
    UNIQUE (workspace_id,connector_id,channel),
    FOREIGN KEY (workspace_id,connector_id) REFERENCES connectors(workspace_id,id),
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id,creator_id) REFERENCES actors(workspace_id,id)
);

-- What Slack calls a file that a message there shows. The row stays until the copy there is deleted, also
-- when the file here is gone.
CREATE TABLE slack_files (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    connector_id uuid NOT NULL,
    file_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    item text NOT NULL,
    slack_file text NOT NULL,
    PRIMARY KEY (workspace_id,connector_id,file_id),
    FOREIGN KEY (workspace_id,connector_id) REFERENCES connectors(workspace_id,id)
);
CREATE INDEX slack_files_by_item ON slack_files(workspace_id,connector_id,item);

-- A file goes with what it hung on.
CREATE FUNCTION zack_drop_file() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM files WHERE workspace_id=OLD.workspace_id AND id=OLD.file_id;
    RETURN NULL;
END $$;
CREATE TRIGGER drop_file AFTER DELETE ON attachments
    FOR EACH ROW EXECUTE FUNCTION zack_drop_file();

-- Lines of a source leave with what they came from.
CREATE FUNCTION zack_end_origin() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM project_sources WHERE workspace_id=OLD.workspace_id AND origin=OLD.id;
    RETURN NULL;
END $$;
CREATE TRIGGER end_origin AFTER DELETE ON slack_channels
    FOR EACH ROW EXECUTE FUNCTION zack_end_origin();

DO $$
DECLARE
    t text;
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    FOREACH t IN ARRAY ARRAY['project_sources','attachments','slack_channels','slack_files'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace())',t);
        IF provision THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO zack_runtime',t);
        END IF;
    END LOOP;
END $$;
