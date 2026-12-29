SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- The computers of a person that reach each other. See docs/ROAD.md. A row never goes away: the others
-- follow the signatures through it, also after it was removed.
CREATE TABLE machines (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    person_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    -- Its own key for the way there. Whoever holds the other half is this computer.
    key bytea NOT NULL UNIQUE CHECK (octet_length(key)=32),
    system text NOT NULL CHECK (length(system) BETWEEN 1 AND 40),
    root boolean NOT NULL,
    -- These come together, from a computer that already was one of them. Until then it is nobody.
    name text CHECK (name ~ '^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$'),
    signed_by bytea CHECK (octet_length(signed_by)=32),
    signed_ms bigint,
    signature bytea CHECK (octet_length(signature)=64),
    -- It may go to the others. Part of what is signed, so nobody can change it here.
    reaches boolean,
    CHECK (num_nulls(name,signed_by,signed_ms,signature,reaches) IN (0,5)),
    -- What it says itself: it lets nobody in. Only somebody at that computer can open it again.
    closed boolean NOT NULL DEFAULT false,
    removed_at timestamptz,
    -- When it was told to end what others do there, and when it looked and did so.
    asked_at timestamptz,
    looked_at timestamptz,
    FOREIGN KEY (workspace_id,person_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,connection_id) REFERENCES connections(workspace_id,id)
);
CREATE UNIQUE INDEX machines_name ON machines(workspace_id,person_id,name) WHERE removed_at IS NULL;
CREATE UNIQUE INDEX machines_connection ON machines(workspace_id,connection_id) WHERE removed_at IS NULL;

-- The line that adds a computer has a code, which lives like the other one-time codes.
-- squawk-ignore ban-drop-constraint -- the wider one takes its place in the same step
ALTER TABLE auth_challenges DROP CONSTRAINT auth_challenges_kind_check;
ALTER TABLE auth_challenges ADD CONSTRAINT auth_challenges_kind_check
    CHECK (kind IN ('otp','magic_link','device','nonce','oauth_state','csrf','computer')) NOT VALID;

DO $$
BEGIN
    ALTER TABLE machines ENABLE ROW LEVEL SECURITY;
    ALTER TABLE machines FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON machines USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON machines TO zack_runtime;
    END IF;
END $$;
