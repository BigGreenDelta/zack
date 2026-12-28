SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Who a project talks to, and what was said. The next step of a contact is an ordinary issue, so
-- it needs neither a table nor a reminder of its own.
CREATE TABLE contacts (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    project_id uuid NOT NULL,
    creator_id uuid NOT NULL,
    owner_id uuid,
    next_id uuid,
    scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    stage text NOT NULL DEFAULT 'lead' CHECK (stage IN ('lead','talking','offer','won','lost')),
    name text NOT NULL CHECK (btrim(name) <> '' AND length(name) <= 180),
    company text CHECK (length(company) <= 160),
    email text CHECK (length(email) <= 254),
    phone text CHECK (length(phone) <= 60),
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    FOREIGN KEY (workspace_id,creator_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,next_id) REFERENCES issues(workspace_id,id)
);
CREATE INDEX contacts_by_project ON contacts(workspace_id,project_id,lower(name),id);
CREATE INDEX contacts_by_next ON contacts(workspace_id,next_id) WHERE next_id IS NOT NULL;

CREATE TABLE contact_notes (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    contact_id uuid NOT NULL,
    author_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('note','meeting')),
    at timestamptz NOT NULL,
    text text NOT NULL CHECK (btrim(text) <> '' AND length(text) <= 20000),
    attendees text[] NOT NULL DEFAULT '{}' CHECK (cardinality(attendees) <= 50),
    FOREIGN KEY (workspace_id,contact_id) REFERENCES contacts(workspace_id,id),
    FOREIGN KEY (workspace_id,author_id) REFERENCES actors(workspace_id,id)
);
CREATE INDEX contact_timeline ON contact_notes(workspace_id,contact_id,at DESC,id DESC);

-- One more kind. Every row already passed the shorter list, so nothing has to be scanned again. The
-- check that is dropped is replaced by the wider one in the same statement.
ALTER TABLE memory_entities
    -- squawk-ignore ban-drop-constraint
    DROP CONSTRAINT memory_entities_kind_check,
    ADD CONSTRAINT memory_entities_kind_check
        CHECK (kind IN ('issue','project','page','fact','actor','comment','contact')) NOT VALID;

DO $$
DECLARE
    t text;
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    FOREACH t IN ARRAY ARRAY['contacts','contact_notes'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace())',t);
        IF provision THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO zack_runtime',t);
        END IF;
    END LOOP;
END $$;
