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
    billable boolean NOT NULL DEFAULT false,
    rate_cents integer CHECK (rate_cents >= 0),
    -- What an import knows it by, and what it said last.
    external_ref text CHECK (length(external_ref) <= 200),
    print text,
    CHECK (NOT agent OR session_id IS NOT NULL AND NOT billable),
    CHECK ((external_ref IS NULL) = (print IS NULL)),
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

-- Days that are settled, for one person or for everybody.
CREATE TABLE time_locks (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    archived_at timestamptz,
    person_id uuid,
    from_day date,
    until_day date NOT NULL CHECK (until_day >= from_day),
    FOREIGN KEY (workspace_id,person_id) REFERENCES actors(workspace_id,id)
);

DO $$
DECLARE
    t text;
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    FOREACH t IN ARRAY ARRAY['time_entries','time_projects','time_locks'] LOOP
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
