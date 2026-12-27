-- The pool sets both values with set_config(..., true) inside each transaction.
CREATE FUNCTION zack_current_workspace() RETURNS uuid LANGUAGE sql STABLE AS $$
    SELECT NULLIF(current_setting('zack.workspace_id', true),'')::uuid
$$;
CREATE FUNCTION zack_current_actor() RETURNS uuid LANGUAGE sql STABLE AS $$
    SELECT NULLIF(current_setting('zack.actor_id', true),'')::uuid
$$;

DO $$ BEGIN
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        CREATE ROLE zack_runtime NOLOGIN NOSUPERUSER NOBYPASSRLS;
    END IF;
EXCEPTION WHEN insufficient_privilege THEN
    RAISE NOTICE 'Provision a non-owner runtime role separately';
END $$;

DO $$
DECLARE
    t text;
    tenant_column text;
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime' AND (rolsuper OR rolbypassrls)) THEN
        RAISE EXCEPTION 'runtime role must not bypass RLS';
    END IF;
    IF provision THEN
        GRANT USAGE ON SCHEMA public TO zack_runtime;
    END IF;
    FOREACH t IN ARRAY ARRAY[
        'workspaces',
        'actors',
        'connections',
        'auth_challenges',
        'token_families',
        'agent_sessions',
        'operation_receipts',
        'audit_events',
        'sync_log',
        'projects',
        'milestones',
        'cycles',
        'labels',
        'saved_views',
        'issues',
        'issue_labels',
        'issue_relations',
        'comments',
        'proposals',
        'requests',
        'request_messages',
        'pages',
        'page_versions',
        'page_aliases',
        'memory_facts',
        'memory_entities',
        'memory_edges',
        'search_documents',
        'key_collections',
        'secrets',
        'secret_versions',
        'actor_public_keys',
        'key_batches',
        'key_leases',
        'one_use_secrets',
        'connectors',
        'connector_deliveries',
        'pr_links',
        'notification_outbox',
        'migration_map'
    ] LOOP
        tenant_column := CASE WHEN t='workspaces' THEN 'id' ELSE 'workspace_id' END;
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (%I=zack_current_workspace()) WITH CHECK (%I=zack_current_workspace())',t,tenant_column,tenant_column);
        IF provision THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO zack_runtime',t);
        END IF;
    END LOOP;
    IF provision THEN
        REVOKE UPDATE, DELETE ON page_aliases, page_versions, audit_events FROM zack_runtime;
        REVOKE UPDATE ON memory_facts FROM zack_runtime;
        GRANT UPDATE (valid_until, superseded_by, updated_at, rev, archived_at) ON memory_facts TO zack_runtime;
    END IF;
END $$;
