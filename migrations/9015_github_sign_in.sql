-- One organization per workspace. Its name may be reused by somebody else.
SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';

CREATE TABLE IF NOT EXISTS github_organizations (
    workspace_id uuid PRIMARY KEY REFERENCES workspaces(id),
    organization_id bigint NOT NULL CHECK (organization_id > 0),
    login text NOT NULL,
    revision uuid NOT NULL DEFAULT gen_random_uuid()
);

-- Keep the numeric identity after a refusal or removal, without the credential.
CREATE TABLE IF NOT EXISTS github_sign_ins (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    github_id bigint NOT NULL CHECK (github_id > 0),
    PRIMARY KEY (workspace_id,github_id),
    actor_id uuid NOT NULL,
    created_actor boolean NOT NULL DEFAULT false,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    UNIQUE (workspace_id,actor_id),
    login text NOT NULL,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    checked_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    last_success_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    status text NOT NULL CHECK (status IN ('active','unavailable','refused','disconnected','removed')),
    epoch bigint,
    envelope bytea[],
    CHECK ((status IN ('active','unavailable')) = (envelope IS NOT NULL)),
    CHECK ((epoch IS NULL) = (envelope IS NULL)),
    CHECK (epoch > 0 AND cardinality(envelope)=5)
);

DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['github_organizations','github_sign_ins'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        IF NOT EXISTS (SELECT FROM pg_policy WHERE polrelid=t::regclass AND polname='tenant') THEN
            EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace())
                            WITH CHECK (workspace_id=zack_current_workspace())',t);
        END IF;
        IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO zack_runtime',t);
        END IF;
    END LOOP;
END $$;
