SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- The parts of Zack that a company does not use. No row means that everything is on. Hiding a part
-- deletes nothing: its records stay where they are and come back with it.
CREATE TABLE workspace_parts (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    -- The workspace again, so that replicas read it like every other record.
    id uuid NOT NULL CHECK (id=workspace_id),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    off text[] NOT NULL DEFAULT '{}'
);

-- The morning mail. Off until the person asks for it.
ALTER TABLE actors ADD COLUMN digest boolean NOT NULL DEFAULT false;
ALTER TABLE actors ADD COLUMN digest_zone text NOT NULL DEFAULT 'UTC';
-- What it is written in, as a browser would ask for it. English without one.
ALTER TABLE actors ADD COLUMN digest_language text;
-- The last day it was looked at, so that two servers never send the same mail.
ALTER TABLE actors ADD COLUMN digest_day date;

DO $$
BEGIN
    ALTER TABLE workspace_parts ENABLE ROW LEVEL SECURITY;
    ALTER TABLE workspace_parts FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON workspace_parts USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE ON workspace_parts TO zack_runtime;
    END IF;
END $$;
