ALTER TABLE key_batches
    DROP CONSTRAINT key_batches_minutes_check,
    ADD CONSTRAINT key_batches_minutes_check CHECK (minutes IN (15,30,60,480,1440));

ALTER TABLE requests
    ADD COLUMN key_batch_id uuid,
    ADD COLUMN snoozed_until timestamptz,
    ADD FOREIGN KEY (workspace_id,key_batch_id) REFERENCES key_batches(workspace_id,id)
        DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE projects
    ADD COLUMN goal text,
    ADD COLUMN lead_id uuid,
    ADD COLUMN start_date date,
    ADD COLUMN target_date date,
    ADD FOREIGN KEY (workspace_id,lead_id) REFERENCES actors(workspace_id,id);

ALTER TABLE cycles ALTER COLUMN project_id DROP NOT NULL;

-- A workspace cycle can cover issues with or without a project. A scoped
-- cycle must still match the issue's project, including after a scope change.
ALTER TABLE issues
    DROP CONSTRAINT issues_check1,
    ADD CHECK (project_id IS NOT NULL OR milestone_id IS NULL),
    DROP CONSTRAINT issues_workspace_id_project_id_cycle_id_fkey,
    ADD FOREIGN KEY (workspace_id,cycle_id) REFERENCES cycles(workspace_id,id);

CREATE FUNCTION check_issue_cycle_scope() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    scope_project uuid;
BEGIN
    SELECT project_id INTO scope_project FROM cycles
        WHERE workspace_id=NEW.workspace_id AND id=NEW.cycle_id FOR SHARE;
    IF scope_project IS NOT NULL AND scope_project IS DISTINCT FROM NEW.project_id THEN
        RAISE EXCEPTION 'cycle belongs to another project' USING ERRCODE='23503';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER issue_cycle_scope BEFORE INSERT OR UPDATE OF workspace_id,project_id,cycle_id
    ON issues FOR EACH ROW WHEN (NEW.cycle_id IS NOT NULL)
    EXECUTE FUNCTION check_issue_cycle_scope();

CREATE FUNCTION check_cycle_issues() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT FROM issues WHERE workspace_id=NEW.workspace_id
               AND cycle_id=NEW.id AND project_id IS DISTINCT FROM NEW.project_id) THEN
        RAISE EXCEPTION 'cycle contains issues outside this project' USING ERRCODE='23503';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER cycle_issue_scope AFTER UPDATE OF project_id ON cycles FOR EACH ROW
    WHEN (NEW.project_id IS NOT NULL AND NEW.project_id IS DISTINCT FROM OLD.project_id)
    EXECUTE FUNCTION check_cycle_issues();

CREATE TABLE api_tokens (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    actor_id uuid NOT NULL,
    name text NOT NULL,
    prefix text NOT NULL UNIQUE,
    token_hash text NOT NULL,
    last_used_at timestamptz,
    revoked_at timestamptz,
    app_session boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id)
);

CREATE TABLE removed_logins (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    email text NOT NULL,
    removed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,email)
);

CREATE TABLE files (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    name text NOT NULL,
    mime text NOT NULL,
    size integer NOT NULL CHECK (size = octet_length(data)),
    data bytea NOT NULL,
    owner_only boolean NOT NULL DEFAULT false,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    PRIMARY KEY (workspace_id,id),
    FOREIGN KEY (workspace_id,created_by) REFERENCES actors(workspace_id,id)
);

ALTER TABLE search_documents ADD COLUMN ts_multi tsvector GENERATED ALWAYS AS (
    to_tsvector('german', title || ' ' || normalized_text) ||
    to_tsvector('english', title || ' ' || normalized_text) ||
    to_tsvector('simple', title || ' ' || normalized_text)
) STORED;
CREATE INDEX search_multi_fts ON search_documents USING gin(ts_multi);

DO $$
DECLARE
    t text;
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    FOREACH t IN ARRAY ARRAY['api_tokens','removed_logins','files'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace())',t);
        IF provision THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO zack_runtime',t);
        END IF;
    END LOOP;
    IF provision THEN
        REVOKE UPDATE, DELETE ON removed_logins FROM zack_runtime;
    END IF;
END $$;
