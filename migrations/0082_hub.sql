SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- Services that Zack calls for agents over MCP. Who may use one stands in `passes`.
CREATE TABLE hub_servers (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    -- The first half of the name of a tool.
    slug text NOT NULL CHECK (slug ~ '^[a-z][a-z0-9-]{0,39}$'),
    UNIQUE (workspace_id,slug),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    url text NOT NULL CHECK (url ~ '^https://' AND length(url) <= 2000),
    -- One sign-in for everybody, one for each person, a key, or nothing at all.
    account text NOT NULL CHECK (account IN ('none','shared','each','key')),
    -- An owner or admin entered the address. Nobody looked at the service before.
    own boolean NOT NULL DEFAULT false,
    connected_by uuid NOT NULL,
    FOREIGN KEY (workspace_id,connected_by) REFERENCES actors(workspace_id,id),
    connected_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- When its tools were read last. Empty until then, and while it is disconnected.
    listed_at timestamptz
);
-- The sign-in at a service that everybody shares, sealed as a whole: the tokens and what Zack is known as there, or a key.
CREATE TABLE hub_accounts (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    server_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,server_id) REFERENCES hub_servers(workspace_id,id),
    UNIQUE (workspace_id,server_id),
    -- Who pressed Allow over there. It goes when they do.
    signed_in_by uuid NOT NULL,
    FOREIGN KEY (workspace_id,signed_in_by) REFERENCES actors(workspace_id,id),
    epoch bigint NOT NULL CHECK (epoch > 0),
    envelope bytea[] NOT NULL CHECK (cardinality(envelope)=5),
    -- The service does not take it any more, so a person has to sign in again.
    refused boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
-- A sign-in that a person has begun and not finished yet.
CREATE TABLE hub_sign_ins (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    state_digest bytea NOT NULL CHECK (octet_length(state_digest)=32),
    PRIMARY KEY (workspace_id,state_digest),
    -- The service, or google/ and a purpose.
    slug text NOT NULL,
    actor_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    -- The browser session that began it.
    family_id uuid NOT NULL,
    epoch bigint NOT NULL,
    envelope bytea[] NOT NULL CHECK (cardinality(envelope)=5),
    expires_at timestamptz NOT NULL
);
-- What Zack is known as at Google, which has no way to register by itself. The secret is sealed.
CREATE TABLE google_clients (
    workspace_id uuid PRIMARY KEY REFERENCES workspaces(id),
    client_id text NOT NULL CHECK (client_id ~ '^[A-Za-z0-9-]{1,150}[.]apps[.]googleusercontent[.]com$'),
    epoch bigint NOT NULL CHECK (epoch > 0),
    envelope bytea[] NOT NULL CHECK (cardinality(envelope)=5),
    set_by uuid NOT NULL,
    FOREIGN KEY (workspace_id,set_by) REFERENCES actors(workspace_id,id),
    set_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
-- The sign-in of one person at Google for one purpose, sealed. Nobody else uses it.
CREATE TABLE google_accounts (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL,
    PRIMARY KEY (workspace_id,id),
    actor_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    -- mail or files. The code knows what each one may read.
    purpose text NOT NULL CHECK (purpose ~ '^[a-z]{1,20}$'),
    UNIQUE (workspace_id,actor_id,purpose),
    -- Which account they chose there. Only they see it.
    email text NOT NULL CHECK (length(email) BETWEEN 3 AND 254),
    epoch bigint NOT NULL CHECK (epoch > 0),
    envelope bytea[] NOT NULL CHECK (cardinality(envelope)=5),
    -- Google does not take it any more, so the person has to sign in again.
    refused boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE hub_tools (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    server_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,server_id) REFERENCES hub_servers(workspace_id,id),
    name text NOT NULL CHECK (name ~ '^[A-Za-z0-9_.-]{1,128}$'),
    PRIMARY KEY (workspace_id,server_id,name),
    about text NOT NULL,
    input jsonb NOT NULL,
    -- What the service says about it. It is the word of a stranger.
    read_only boolean NOT NULL,
    destructive boolean NOT NULL,
    fingerprint bytea NOT NULL CHECK (octet_length(fingerprint)=32),
    -- It changed in a way that a person has to look at first.
    state text NOT NULL CHECK (state IN ('on','off','waits')),
    -- The service has it no longer. The row stays, or it could come back as something else.
    gone boolean NOT NULL DEFAULT false,
    words tsvector NOT NULL
);
-- Every call, noted before it is made. Never what was sent or answered.
CREATE TABLE hub_calls (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    actor_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,connection_id,actor_id) REFERENCES connections(workspace_id,id,actor_id),
    -- Who and when stand there.
    use_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,use_id) REFERENCES pass_uses(workspace_id,id),
    server_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,server_id) REFERENCES hub_servers(workspace_id,id),
    tool text NOT NULL,
    idempotency_key text NOT NULL CHECK (idempotency_key ~ '^[ -~]{16,128}$'),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- Empty when no answer arrived. The service may have acted all the same.
    outcome text CHECK (outcome IN ('answered','failed')),
    -- A second try with the same key must not reach the service again.
    UNIQUE (workspace_id,connection_id,idempotency_key)
);
DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['hub_servers','hub_accounts','hub_sign_ins','hub_tools','hub_calls',
            'google_clients','google_accounts'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace())
            WITH CHECK (workspace_id=zack_current_workspace())',t);
    END LOOP;
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT,INSERT,UPDATE ON hub_servers,hub_tools,google_clients TO zack_runtime;
        GRANT SELECT,INSERT,UPDATE,DELETE ON hub_accounts,hub_sign_ins,google_accounts TO zack_runtime;
        GRANT SELECT,INSERT,UPDATE (outcome) ON hub_calls TO zack_runtime;
    END IF;
END $$;
