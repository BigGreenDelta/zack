SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- The keys of some collections need the yes of two different people. Ending that needs two as well,
-- so the first of them only asks.
ALTER TABLE key_collections
    ADD COLUMN two_yeses boolean NOT NULL DEFAULT false,
    ADD COLUMN end_asked_by uuid,
    ADD COLUMN end_asked_at timestamptz,
    ADD CONSTRAINT key_collections_end_asked
        CHECK ((end_asked_by IS NULL)=(end_asked_at IS NULL) AND (two_yeses OR end_asked_by IS NULL)) NOT VALID;
-- A request keeps the rule it was made under, whatever happens to the collection meanwhile.
ALTER TABLE key_batches ADD COLUMN two_yeses boolean NOT NULL DEFAULT false;
-- Who said yes to a request. One person counts once.
CREATE TABLE key_yeses (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    batch_id uuid NOT NULL,
    actor_id uuid NOT NULL,
    PRIMARY KEY (workspace_id,batch_id,actor_id),
    FOREIGN KEY (workspace_id,batch_id) REFERENCES key_batches(workspace_id,id),
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    said_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
ALTER TABLE key_yeses ENABLE ROW LEVEL SECURITY;
ALTER TABLE key_yeses FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON key_yeses
    USING (workspace_id=zack_current_workspace())
    WITH CHECK (workspace_id=zack_current_workspace());
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        -- A yes is never taken back or changed. A no ends the request.
        GRANT SELECT,INSERT ON key_yeses TO zack_runtime;
    END IF;
END $$;
