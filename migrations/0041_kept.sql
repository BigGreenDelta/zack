-- A link proves that somebody was invited, never who they were before.
SET LOCAL lock_timeout = '10s';
SET LOCAL statement_timeout = '60s';

-- What a removed person kept to themselves, while nobody has proven yet that they are back. `id` is
-- an actor that nobody can be. It holds those things in place of `actor_id`, so every rule about who
-- may read them stays as it is. `email` is the address that opens them again.
CREATE TABLE kept (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    actor_id uuid NOT NULL,
    email text NOT NULL CHECK (email=lower(email)),
    opened_at timestamptz,
    FOREIGN KEY (workspace_id,id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id)
);
CREATE INDEX kept_closed ON kept(workspace_id,actor_id) WHERE opened_at IS NULL;

-- What an import kept for one person alone waits for the proof too.
DROP POLICY reader ON legacy_records;
CREATE POLICY reader ON legacy_records FOR SELECT USING (
    workspace_id=zack_current_workspace() AND EXISTS (
        SELECT FROM actors a WHERE a.workspace_id=legacy_records.workspace_id AND a.id=zack_current_actor()
        AND a.kind='human' AND a.enabled AND a.archived_at IS NULL
        AND CASE WHEN private_to IS NULL THEN a.role='owner' ELSE a.id=private_to END)
    AND NOT EXISTS (
        SELECT FROM kept k WHERE k.workspace_id=legacy_records.workspace_id AND k.actor_id=private_to
        AND k.opened_at IS NULL));

-- A request and the connection it came from name the same person. Both move in one transaction, so
-- they have to agree at the end of it and not after every statement.
ALTER TABLE requests
    ALTER CONSTRAINT requests_workspace_id_requester_connection_id_requester_id_fkey DEFERRABLE,
    ALTER CONSTRAINT requests_workspace_id_claimant_connection_id_claimed_by_fkey DEFERRABLE;
ALTER TABLE key_batches
    ALTER CONSTRAINT key_batches_workspace_id_target_connection_id_target_actor_fkey DEFERRABLE;
ALTER TABLE key_leases
    ALTER CONSTRAINT key_leases_workspace_id_target_connection_id_target_actor__fkey DEFERRABLE;

-- Which workspace a server belongs to depends on which ones have people. Row security would answer
-- "none" without a word. Whoever sets this for one transaction sees the ids and nothing inside.
CREATE POLICY listing ON workspaces FOR SELECT
    USING (current_setting('zack.listing',true)='on');

DO $$
DECLARE
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    ALTER TABLE kept ENABLE ROW LEVEL SECURITY;
    ALTER TABLE kept FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON kept USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF provision THEN
        GRANT SELECT, INSERT, UPDATE ON kept TO zack_runtime;
        -- The owner of these moves with the page.
        GRANT UPDATE(owner_id,slug) ON page_aliases TO zack_runtime;
        GRANT UPDATE(owner_id) ON page_versions, memory_facts TO zack_runtime;
    END IF;
END $$;
