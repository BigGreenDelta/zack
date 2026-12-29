SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- A mail sent to the address of the team in blind copy lands on its people.

-- The part of that address nobody can guess. A new one ends the old one.
CREATE TABLE mail_boxes (
    workspace_id uuid PRIMARY KEY REFERENCES workspaces(id),
    key text NOT NULL CHECK (key ~ '^[0-9a-f]{32}$'),
    -- The address as the settings show it. None while the server cannot receive mail.
    address text CHECK (length(address) <= 320),
    made_at timestamptz NOT NULL DEFAULT now()
);

-- Every mail counts once. The digest of its message id, so no address or subject is kept here.
CREATE TABLE mail_seen (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    digest bytea NOT NULL CHECK (octet_length(digest)=32),
    at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,digest)
);

DO $$
DECLARE
    t text;
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    FOREACH t IN ARRAY ARRAY['mail_boxes','mail_seen'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace())',t);
        IF provision THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE ON %I TO zack_runtime',t);
        END IF;
    END LOOP;
END $$;
