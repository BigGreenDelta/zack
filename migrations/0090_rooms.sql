SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- How this team calls itself towards people outside, as a proposal for the next page. 0088 adds it too, whichever comes first.
ALTER TABLE workspaces ADD COLUMN IF NOT EXISTS company text;
-- What somebody outside may see and answer: one question about an issue, or the page of a project for
-- a customer. Who is outside never becomes an actor, so nothing here goes through `passes` or `rights`.
CREATE TABLE rooms (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    issue_id uuid,
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id),
    project_id uuid,
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    CHECK ((issue_id IS NULL) <> (project_id IS NULL)),
    -- Whoever asked. They read along, and it ends when they leave.
    host_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,host_id) REFERENCES actors(workspace_id,id),
    -- As the host released it. A later change of the issue or of the company's name does not get out.
    company text NOT NULL CHECK (length(btrim(company)) BETWEEN 1 AND 80),
    title text NOT NULL CHECK (length(btrim(title)) BETWEEN 1 AND 180),
    body text NOT NULL CHECK (length(body) <= 16000),
    -- The customer sees how much of the project is done, and its milestones.
    progress boolean NOT NULL DEFAULT false CHECK (NOT progress OR project_id IS NOT NULL),
    until timestamptz NOT NULL,
    ended_at timestamptz,
    -- Empty when the time was over or the issue was closed.
    ended_by uuid,
    CHECK (ended_by IS NULL OR ended_at IS NOT NULL),
    FOREIGN KEY (workspace_id,ended_by) REFERENCES actors(workspace_id,id),
    -- What the host's own agent would answer. It goes out when the host sends it, and never by itself.
    -- The number counts them, so nobody sends another one than they read.
    suggestion text CHECK (length(btrim(suggestion)) BETWEEN 1 AND 16000),
    suggested integer NOT NULL DEFAULT 0,
    -- The card that tells the host about an answer.
    notice_id uuid,
    FOREIGN KEY (workspace_id,notice_id) REFERENCES requests(workspace_id,id)
);
CREATE INDEX rooms_open ON rooms(workspace_id,until) WHERE ended_at IS NULL;
CREATE INDEX rooms_notice ON rooms(workspace_id) WHERE ended_at IS NOT NULL AND notice_id IS NOT NULL;
CREATE INDEX rooms_issue ON rooms(workspace_id,issue_id) WHERE issue_id IS NOT NULL;
CREATE INDEX rooms_project ON rooms(workspace_id,project_id) WHERE project_id IS NOT NULL;
-- Who gets in, one row for each link. The link itself is made from the id and stands nowhere.
CREATE TABLE room_grants (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    room_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,room_id) REFERENCES rooms(workspace_id,id),
    UNIQUE (workspace_id,room_id,id),
    -- A helper is an agent of the host. It suggests answers here and gets in nowhere else.
    role text NOT NULL CHECK (role IN ('guest','customer','helper')),
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 80),
    given_by uuid NOT NULL,
    FOREIGN KEY (workspace_id,given_by) REFERENCES actors(workspace_id,id),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- Nobody outside gets in for ever.
    until timestamptz NOT NULL,
    ended_at timestamptz,
    ended_by uuid,
    CHECK (ended_by IS NULL OR ended_at IS NOT NULL),
    FOREIGN KEY (workspace_id,ended_by) REFERENCES actors(workspace_id,id)
);
-- What was said, in order. It stays with the host after the end, until somebody deletes the room.
CREATE TABLE room_messages (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    room_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,room_id) REFERENCES rooms(workspace_id,id),
    n integer NOT NULL CHECK (n BETWEEN 1 AND 200),
    PRIMARY KEY (workspace_id,room_id,n),
    -- Either somebody with a link, or the host in their own browser.
    grant_id uuid,
    FOREIGN KEY (workspace_id,room_id,grant_id) REFERENCES room_grants(workspace_id,room_id,id),
    actor_id uuid,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    CHECK ((grant_id IS NULL) <> (actor_id IS NULL)),
    -- It came from a program and not from the page.
    program boolean NOT NULL,
    text text NOT NULL CHECK (length(btrim(text)) BETWEEN 1 AND 16000),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- The form it was sent with. A second press sends nothing.
    once uuid,
    UNIQUE (workspace_id,room_id,once)
);
-- Copies of files, for as long as the room is open.
CREATE TABLE room_files (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    room_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,room_id) REFERENCES rooms(workspace_id,id),
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 120),
    bytes bytea NOT NULL CHECK (octet_length(bytes) BETWEEN 1 AND 3145728),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX room_files_room ON room_files(workspace_id,room_id,created_at);
DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['rooms','room_grants','room_messages','room_files'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace())
            WITH CHECK (workspace_id=zack_current_workspace())',t);
    END LOOP;
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        -- What was released and said never changes. It goes as a whole, when somebody deletes the room.
        GRANT SELECT,INSERT,DELETE,UPDATE (until,ended_at,ended_by,suggestion,suggested,notice_id) ON rooms TO zack_runtime;
        GRANT SELECT,INSERT,DELETE,UPDATE (until,ended_at,ended_by) ON room_grants TO zack_runtime;
        GRANT SELECT,INSERT,DELETE ON room_messages TO zack_runtime;
        GRANT SELECT,INSERT,DELETE ON room_files TO zack_runtime;
    END IF;
END $$;
-- Whether anybody but the host gets in right now.
CREATE FUNCTION zack_room_open(r rooms) RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT r.ended_at IS NULL AND r.until>clock_timestamp() AND EXISTS(
        SELECT FROM actors h WHERE h.workspace_id=r.workspace_id AND h.id=r.host_id
          AND h.kind='human' AND h.enabled AND h.archived_at IS NULL)
$$;
-- The end of a room ends every link to it and deletes the copies of the files.
CREATE FUNCTION zack_end_room() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    UPDATE room_grants SET ended_at=NEW.ended_at,ended_by=NEW.ended_by
        WHERE workspace_id=NEW.workspace_id AND room_id=NEW.id AND ended_at IS NULL;
    DELETE FROM room_files WHERE workspace_id=NEW.workspace_id AND room_id=NEW.id;
    RETURN NULL;
END $$;
CREATE TRIGGER end_room AFTER UPDATE OF ended_at ON rooms
    FOR EACH ROW WHEN (OLD.ended_at IS NULL AND NEW.ended_at IS NOT NULL) EXECUTE FUNCTION zack_end_room();
-- Opening the issue or the project again does not bring its rooms back, and neither does a host who returns.
CREATE FUNCTION zack_end_rooms_of() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF TG_TABLE_NAME='issues' THEN
        UPDATE rooms SET ended_at=clock_timestamp()
            WHERE workspace_id=NEW.workspace_id AND issue_id=NEW.id AND ended_at IS NULL;
    ELSIF TG_TABLE_NAME='actors' THEN
        UPDATE rooms SET ended_at=clock_timestamp()
            WHERE workspace_id=NEW.workspace_id AND host_id=NEW.id AND ended_at IS NULL;
    ELSE
        -- Its issues are out of sight as well.
        UPDATE rooms SET ended_at=clock_timestamp()
            WHERE workspace_id=NEW.workspace_id AND ended_at IS NULL AND (project_id=NEW.id
                OR issue_id IN (SELECT id FROM issues WHERE workspace_id=NEW.workspace_id AND project_id=NEW.id));
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER end_rooms AFTER UPDATE OF status,archived_at ON issues
    FOR EACH ROW WHEN (NEW.status IN ('done','canceled') OR NEW.archived_at IS NOT NULL)
    EXECUTE FUNCTION zack_end_rooms_of();
CREATE TRIGGER end_rooms AFTER UPDATE OF archived_at ON projects
    FOR EACH ROW WHEN (NEW.archived_at IS NOT NULL) EXECUTE FUNCTION zack_end_rooms_of();
CREATE TRIGGER end_rooms AFTER UPDATE OF enabled,archived_at ON actors
    FOR EACH ROW WHEN (NEW.kind='human' AND (NOT NEW.enabled OR NEW.archived_at IS NOT NULL))
    EXECUTE FUNCTION zack_end_rooms_of();
