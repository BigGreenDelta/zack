SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- Who worked on what, for how long. See docs/TIME.md.
CREATE TABLE time_entries (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    -- Whose time it is, and who wrote it down.
    person_id uuid NOT NULL,
    author_id uuid NOT NULL,
    -- The own work of an agent in one session. It is nobody's time until the person takes it.
    agent boolean NOT NULL DEFAULT false,
    session_id uuid,
    project_id uuid,
    issue_id uuid,
    note text CHECK (btrim(note) <> '' AND length(note) <= 4000),
    started_at timestamptz NOT NULL,
    ended_at timestamptz CHECK (ended_at >= started_at),
    -- The date on which it began, where the person was.
    zone text NOT NULL CHECK (length(zone) <= 64),
    day date NOT NULL,
    -- Started with the timer. Those of one person do not overlap.
    timer boolean NOT NULL DEFAULT false,
    -- It ended because the next one began.
    cut boolean NOT NULL DEFAULT false,
    -- It still ran when its day was settled, so it is in no settled sum.
    late boolean NOT NULL DEFAULT false,
    billable boolean NOT NULL DEFAULT false,
    -- What an hour of it costs, from the moment it was saved. No rate is an answer as well.
    rate_cents integer CHECK (rate_cents >= 0),
    currency text CHECK (currency ~ '^[A-Z]{3}$'),
    -- What an import knows it by, and what it said last. A table without IDs has a name of its own
    -- for the same hours.
    external_ref text CHECK (length(external_ref) <= 200),
    print text,
    table_ref text CHECK (length(table_ref) <= 200),
    table_print text,
    CHECK (NOT agent OR session_id IS NOT NULL AND NOT billable),
    CHECK ((rate_cents IS NULL) = (currency IS NULL)),
    CHECK ((external_ref IS NULL) = (print IS NULL)),
    CHECK ((table_ref IS NULL) = (table_print IS NULL)),
    FOREIGN KEY (workspace_id,person_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,author_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,session_id) REFERENCES agent_sessions(workspace_id,id),
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id)
);
CREATE UNIQUE INDEX one_timer ON time_entries(workspace_id,person_id)
    WHERE ended_at IS NULL AND NOT agent AND archived_at IS NULL;
CREATE UNIQUE INDEX one_agent_timer ON time_entries(workspace_id,session_id)
    WHERE ended_at IS NULL AND agent AND archived_at IS NULL;
CREATE UNIQUE INDEX time_by_source ON time_entries(workspace_id,external_ref) WHERE external_ref IS NOT NULL;
CREATE UNIQUE INDEX time_by_table ON time_entries(workspace_id,table_ref) WHERE table_ref IS NOT NULL;
CREATE INDEX time_by_person ON time_entries(workspace_id,person_id,started_at DESC,id DESC);
CREATE INDEX time_by_day ON time_entries(workspace_id,day);
CREATE INDEX time_by_project ON time_entries(workspace_id,project_id,updated_at);
CREATE INDEX time_by_issue ON time_entries(workspace_id,issue_id) WHERE issue_id IS NOT NULL;

-- What hours are worth. The id is the one of the project.
CREATE TABLE time_projects (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    billable boolean NOT NULL DEFAULT false,
    rate_cents integer CHECK (rate_cents >= 0),
    currency text NOT NULL DEFAULT 'EUR' CHECK (currency ~ '^[A-Z]{3}$'),
    budget_minutes integer CHECK (budget_minutes > 0),
    FOREIGN KEY (workspace_id,id) REFERENCES projects(workspace_id,id)
);

-- Days that are closed, for one person or for everybody. A person hands in a week, an admin settles
-- it or gives it back.
CREATE TABLE time_locks (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    person_id uuid,
    from_day date,
    until_day date NOT NULL CHECK (until_day >= from_day),
    state text NOT NULL DEFAULT 'settled' CHECK (state IN ('handed_in','settled','returned')),
    -- Why a week came back.
    note text CHECK (btrim(note) <> '' AND length(note) <= 1000),
    CHECK (state = 'settled' OR person_id IS NOT NULL AND from_day IS NOT NULL
        AND extract(isodow FROM from_day) = 1 AND until_day = from_day + 6),
    FOREIGN KEY (workspace_id,person_id) REFERENCES actors(workspace_id,id)
);
CREATE UNIQUE INDEX one_week ON time_locks(workspace_id,person_id,from_day)
    WHERE state <> 'settled' AND archived_at IS NULL;

-- What an import did, so that it can be taken back as a whole.
CREATE TABLE time_imports (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    event_id uuid NOT NULL,
    entry_id uuid NOT NULL,
    -- The revision it left behind.
    rev bigint NOT NULL,
    -- The entry before. Null: there was none.
    was jsonb
);
CREATE INDEX time_imports_by_event ON time_imports(workspace_id,event_id);
CREATE INDEX time_imports_by_entry ON time_imports(workspace_id,entry_id);

DO $$
DECLARE
    t text;
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    FOREACH t IN ARRAY ARRAY['time_entries','time_projects','time_locks','time_imports'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace())',t);
        IF provision THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO zack_runtime',t);
        END IF;
    END LOOP;
END $$;

-- Every copy loads once more, because it now says who sees everybody's time.
ALTER TABLE workspaces NO FORCE ROW LEVEL SECURITY;
UPDATE workspaces SET access_epoch=access_epoch+1;
ALTER TABLE workspaces FORCE ROW LEVEL SECURITY;
