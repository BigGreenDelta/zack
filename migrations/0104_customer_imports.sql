SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Customers from another program. A run is read into rows first, looked at, written in small steps and
-- can be taken back as a whole, however many records it brought.

CREATE TABLE crm_imports (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    updated_at timestamptz NOT NULL DEFAULT now(),
    ended_at timestamptz,
    -- Whoever started it. The server goes on in their name, over this sign-in and with what it may see.
    actor_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    private boolean NOT NULL,
    source text NOT NULL CHECK (source IN ('hubspot','csv')),
    -- The account there. Empty until it is known, and for files.
    account text NOT NULL DEFAULT '' CHECK (length(account) <= 180),
    -- The name of the key and its version, never the key.
    key jsonb CHECK (jsonb_typeof(key)='object'),
    mails boolean NOT NULL DEFAULT false,
    zone text NOT NULL DEFAULT 'UTC' CHECK (length(zone) <= 64),
    scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    state text NOT NULL DEFAULT 'reading'
        CHECK (state IN ('reading','ready','writing','done','stopped','failed','undoing','undone')),
    -- What it does again when it goes on after a stop.
    was_state text CHECK (was_state IN ('reading','writing','undoing')),
    -- What a person has to do before it goes on.
    waits jsonb CHECK (jsonb_typeof(waits)='object'),
    -- Where the reader stands.
    place jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(place)='object'),
    counts jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(counts)='object'),
    people jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(people)='array'),
    columns jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(columns)='array'),
    -- The first hundred.
    problems jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(problems)='array'),
    problems_count integer NOT NULL DEFAULT 0 CHECK (problems_count >= 0),
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,connection_id) REFERENCES connections(workspace_id,id)
);
CREATE INDEX crm_imports_running ON crm_imports(workspace_id,updated_at)
    WHERE state IN ('reading','writing','undoing');

-- One record of the other program as it said it, by the names of its columns there. Gone once it is written.
CREATE TABLE import_rows (
    workspace_id uuid NOT NULL,
    run_id uuid NOT NULL,
    of text NOT NULL CHECK (of IN ('field','pipeline','company','contact','deal','note','task')),
    outside_id text NOT NULL CHECK (length(outside_id) BETWEEN 1 AND 200),
    PRIMARY KEY (workspace_id,run_id,of,outside_id),
    place bigint NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data)='object'),
    -- What it is here, and what writing it does: new, changed, same or left_out.
    is_id uuid,
    -- The addresses, domains and names that say who it is.
    keys text[] NOT NULL DEFAULT '{}',
    does text CHECK (does IN ('new','changed','same','left_out')),
    -- What the record looks like after it, as far as the look before the run needs to know.
    plan jsonb CHECK (jsonb_typeof(plan)='object'),
    written boolean NOT NULL DEFAULT false,
    FOREIGN KEY (workspace_id,run_id) REFERENCES crm_imports(workspace_id,id)
);
CREATE INDEX import_rows_in_order ON import_rows(workspace_id,run_id,of,place);
CREATE INDEX import_rows_by_key ON import_rows USING gin(keys) WHERE keys<>'{}';
CREATE INDEX import_rows_by_is ON import_rows(workspace_id,run_id,is_id) WHERE is_id IS NOT NULL;
CREATE INDEX import_rows_left ON import_rows(workspace_id,run_id,of,place) WHERE NOT written;

-- Which record here is which one there. It outlives the run, so the same record never comes twice.
CREATE TABLE import_links (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    source text NOT NULL CHECK (length(source) <= 40),
    account text NOT NULL DEFAULT '' CHECK (length(account) <= 180),
    kind text NOT NULL CHECK (kind IN ('field','pipeline','stage','company','contact','deal','note','task')),
    outside_id text NOT NULL CHECK (length(outside_id) BETWEEN 1 AND 200),
    PRIMARY KEY (workspace_id,source,account,kind,outside_id),
    id uuid NOT NULL,
    run_id uuid NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    -- What each field said there the last time. Who changed something since is told by it.
    seen jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(seen)='object'),
    FOREIGN KEY (workspace_id,run_id) REFERENCES crm_imports(workspace_id,id)
);
CREATE INDEX import_links_by_id ON import_links(workspace_id,id);
CREATE INDEX import_links_by_outside ON import_links(workspace_id,kind,outside_id);
CREATE INDEX import_links_by_run ON import_links(workspace_id,run_id);

-- What a run changed in the links that were there already. Taking the run back puts it there again.
CREATE TABLE import_seen (
    workspace_id uuid NOT NULL,
    run_id uuid NOT NULL,
    source text NOT NULL,
    account text NOT NULL,
    kind text NOT NULL,
    outside_id text NOT NULL,
    PRIMARY KEY (workspace_id,run_id,source,account,kind,outside_id),
    id uuid NOT NULL,
    was_run uuid NOT NULL,
    was jsonb NOT NULL,
    FOREIGN KEY (workspace_id,run_id) REFERENCES crm_imports(workspace_id,id)
);
CREATE INDEX import_seen_by_id ON import_seen(workspace_id,run_id,id);

-- What a run did to a record. `was` holds the columns it changed as they were, and null means that the
-- run made the record. `wrote` holds the same columns as it left them.
CREATE TABLE import_before (
    workspace_id uuid NOT NULL,
    run_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('field','pipeline','company','contact','deal','note','task')),
    id uuid NOT NULL,
    PRIMARY KEY (workspace_id,run_id,kind,id),
    was jsonb CHECK (jsonb_typeof(was)='object'),
    wrote jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(wrote)='object'),
    -- The revision it left behind.
    rev bigint NOT NULL,
    undone boolean NOT NULL DEFAULT false,
    FOREIGN KEY (workspace_id,run_id) REFERENCES crm_imports(workspace_id,id)
);
CREATE INDEX import_before_left ON import_before(workspace_id,run_id,kind,id) WHERE NOT undone;
CREATE INDEX import_before_by_id ON import_before(workspace_id,id);

DO $$
DECLARE
    t text;
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    FOREACH t IN ARRAY ARRAY['crm_imports','import_rows','import_links','import_seen','import_before'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace())',t);
        IF provision THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO zack_runtime',t);
        END IF;
    END LOOP;
END $$;
