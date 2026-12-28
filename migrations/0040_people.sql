-- Who belongs to this server: its first owner and the people that owner invites.
SET LOCAL lock_timeout = '10s';
SET LOCAL statement_timeout = '60s';

-- The one workspace of this server, so nobody has to look up its id. One row. A login under row
-- security cannot list workspaces, but it may read this. `several` says that there was no single one.
CREATE TABLE installation (
    single boolean PRIMARY KEY DEFAULT true CHECK (single),
    workspace_id uuid REFERENCES workspaces(id) ON DELETE SET NULL,
    several boolean NOT NULL DEFAULT false
);
-- The owner of the tables is bound by row security too, unless it is a superuser.
ALTER TABLE workspaces NO FORCE ROW LEVEL SECURITY;
INSERT INTO installation(workspace_id,several)
    SELECT CASE WHEN count(*)=1 THEN (array_agg(id))[1] END, count(*)>1 FROM workspaces;
ALTER TABLE workspaces FORCE ROW LEVEL SECURITY;

-- One link, for one person, once. Only its digest is kept. Without an actor it makes the first
-- owner. The actor of an invited person exists from the start, so work can be assigned to them
-- before they join. Until then they have no verified_email, and nobody can sign in as them.
CREATE TABLE invites (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    actor_id uuid,
    created_by uuid,
    -- The only address that may use the link, where its owner named one.
    email text CHECK (email=lower(email)),
    lookup_digest bytea NOT NULL UNIQUE,
    expires_at timestamptz NOT NULL,
    accepted_at timestamptz,
    revoked_at timestamptz,
    -- The browser that used it. A second press of the same button counts as the first.
    browser_digest bytea,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,created_by) REFERENCES actors(workspace_id,id),
    CHECK (accepted_at IS NULL OR (revoked_at IS NULL AND actor_id IS NOT NULL)),
    CHECK (created_by IS NULL OR actor_id IS NOT NULL)
);
CREATE UNIQUE INDEX invite_open ON invites(workspace_id,actor_id) NULLS NOT DISTINCT
    WHERE accepted_at IS NULL AND revoked_at IS NULL;

DO $$
DECLARE
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    ALTER TABLE installation ENABLE ROW LEVEL SECURITY;
    ALTER TABLE installation FORCE ROW LEVEL SECURITY;
    CREATE POLICY everyone ON installation USING (true) WITH CHECK (true);
    ALTER TABLE invites ENABLE ROW LEVEL SECURITY;
    ALTER TABLE invites FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON invites USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF provision THEN
        GRANT SELECT, INSERT, UPDATE ON installation TO zack_runtime;
        GRANT SELECT, INSERT, UPDATE, DELETE ON invites TO zack_runtime;
        -- An owner may let a removed address back in, by a link for exactly that address.
        GRANT DELETE ON removed_logins TO zack_runtime;
    END IF;
END $$;
