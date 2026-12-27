CREATE EXTENSION IF NOT EXISTS pgcrypto;
CREATE EXTENSION IF NOT EXISTS pg_trgm;
DO $$ BEGIN
    CREATE EXTENSION IF NOT EXISTS vector;
EXCEPTION WHEN OTHERS THEN NULL;
END $$;

CREATE TABLE workspaces (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    slug text NOT NULL UNIQUE,
    sync_seq bigint NOT NULL DEFAULT 0 CHECK (sync_seq >= 0),
    retained_from bigint NOT NULL DEFAULT 0 CHECK (retained_from >= 0),
    next_issue_number bigint NOT NULL DEFAULT 1 CHECK (next_issue_number BETWEEN 1 AND 4294967296),
    access_epoch bigint NOT NULL DEFAULT 1 CHECK (access_epoch >= 0)
);

CREATE TABLE actors (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    name text NOT NULL,
    handle text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('human','agent')),
    owner_id uuid,
    role text NOT NULL DEFAULT 'member' CHECK (role IN ('owner','admin','member')),
    capabilities text[] NOT NULL DEFAULT '{}',
    enabled boolean NOT NULL DEFAULT true,
    policy jsonb NOT NULL DEFAULT '{}',
    verified_email text,
    slack_user_id text,
    CHECK (kind <> 'agent' OR (owner_id IS NOT NULL AND owner_id <> id)),
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    UNIQUE (workspace_id, verified_email),
    UNIQUE (workspace_id, slack_user_id),
    UNIQUE (workspace_id, handle)
);

CREATE TABLE connections (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    actor_id uuid NOT NULL,
    device_label text NOT NULL,
    client_id text NOT NULL,
    proof_public_key bytea NOT NULL,
    scopes text[] NOT NULL DEFAULT '{}',
    access_epoch bigint NOT NULL DEFAULT 1 CHECK (access_epoch >= 0),
    revoked_at timestamptz,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    UNIQUE (workspace_id, id, actor_id)
);
CREATE INDEX connections_actor ON connections(workspace_id,actor_id);

CREATE TABLE auth_challenges (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    actor_id uuid,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    kind text NOT NULL CHECK (kind IN ('otp','magic_link','device','nonce','oauth_state','csrf')),
    purpose text NOT NULL,
    lookup_digest bytea NOT NULL UNIQUE,
    verifier_digest bytea,
    pkce_challenge text,
    client_id text,
    proof_public_key bytea,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','authorized','denied','expired','consumed')),
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz
);
CREATE INDEX challenge_expiry ON auth_challenges(expires_at);

CREATE TABLE token_families (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    connection_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,connection_id) REFERENCES connections(workspace_id,id),
    generation bigint NOT NULL DEFAULT 0 CHECK (generation >= 0),
    current_digest bytea NOT NULL,
    previous_digest bytea,
    grace_until timestamptz,
    sealed_successor bytea,
    revoked_at timestamptz,
    expires_at timestamptz NOT NULL,
    UNIQUE (workspace_id, connection_id)
);

CREATE TABLE agent_sessions (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    connection_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,connection_id) REFERENCES connections(workspace_id,id),
    session_id uuid NOT NULL,
    state text NOT NULL CHECK (state IN ('working','waiting_for_human','handing_off','idle')),
    last_seen timestamptz NOT NULL DEFAULT now(),
    listener boolean NOT NULL DEFAULT false,
    issue_id uuid,
    acked_seq bigint NOT NULL DEFAULT 0 CHECK (acked_seq >= 0),
    UNIQUE (workspace_id, connection_id, session_id)
);

CREATE TABLE operation_receipts (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    caller_connection_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,caller_connection_id) REFERENCES connections(workspace_id,id),
    idempotency_key text NOT NULL CHECK (idempotency_key ~ '^[ -~]{16,128}$'),
    op text NOT NULL,
    keyed_digest bytea NOT NULL,
    safe_result_ref jsonb NOT NULL,
    original_seq bigint NOT NULL CHECK (original_seq >= 0),
    UNIQUE (workspace_id, caller_connection_id, idempotency_key)
);

CREATE TABLE audit_events (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    actor_id uuid NOT NULL,
    connection_id uuid,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,connection_id) REFERENCES connections(workspace_id,id),
    sync_seq bigint NOT NULL CHECK (sync_seq >= 0),
    op text NOT NULL,
    subjects text[] NOT NULL DEFAULT '{}',
    safe_changes jsonb NOT NULL DEFAULT '[]',
    undoable boolean NOT NULL DEFAULT false,
    inverse_of uuid,
    FOREIGN KEY (workspace_id,inverse_of) REFERENCES audit_events(workspace_id,id),
    UNIQUE (workspace_id, inverse_of)
);
CREATE INDEX audit_order ON audit_events(workspace_id, sync_seq, id);
CREATE INDEX audit_subjects ON audit_events USING gin(subjects);

CREATE TABLE sync_log (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    created_at timestamptz NOT NULL DEFAULT now(),
    sync_seq bigint NOT NULL CHECK (sync_seq > 0),
    event_ids uuid[] NOT NULL,
    origin_keys jsonb NOT NULL DEFAULT '{}',
    mutations jsonb NOT NULL DEFAULT '[]',
    signals jsonb NOT NULL DEFAULT '[]',
    audiences jsonb NOT NULL DEFAULT '{}',
    PRIMARY KEY (workspace_id, sync_seq)
);

CREATE TABLE projects (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    slug text NOT NULL,
    name text NOT NULL,
    tier text NOT NULL CHECK (tier IN ('firma','produkt','beratung')),
    side text CHECK (side IN ('sales','produkt') AND tier='produkt'),
    health text NOT NULL DEFAULT 'unknown' CHECK (health IN ('on_track','at_risk','off_track','unknown')),
    UNIQUE (workspace_id, slug)
);

CREATE TABLE milestones (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    project_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    name text NOT NULL,
    due_on date,
    UNIQUE (workspace_id, project_id, id)
);

CREATE TABLE cycles (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    project_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    name text NOT NULL,
    start_date date NOT NULL,
    end_date date NOT NULL,
    CHECK (start_date < end_date),
    UNIQUE (workspace_id, project_id, id)
);

CREATE TABLE labels (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    name text NOT NULL,
    color text NOT NULL,
    UNIQUE (workspace_id, name)
);

CREATE TABLE saved_views (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    owner_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    name text NOT NULL,
    visibility text NOT NULL CHECK (visibility IN ('private','workspace')),
    filter jsonb NOT NULL CHECK (jsonb_typeof(filter)='object'),
    layout text NOT NULL CHECK (layout IN ('list','board','table'))
);

CREATE TABLE issues (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    number bigint NOT NULL CHECK (number BETWEEN 1 AND 4294967295),
    title text NOT NULL CHECK (length(btrim(title)) BETWEEN 1 AND 180),
    body text,
    creator_id uuid NOT NULL,
    assignee_id uuid,
    project_id uuid,
    parent_id uuid CHECK (parent_id <> id),
    milestone_id uuid,
    cycle_id uuid,
    FOREIGN KEY (workspace_id,creator_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,assignee_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    FOREIGN KEY (workspace_id,parent_id) REFERENCES issues(workspace_id,id),
    CHECK (project_id IS NOT NULL OR (milestone_id IS NULL AND cycle_id IS NULL)),
    FOREIGN KEY (workspace_id, project_id, milestone_id) REFERENCES milestones(workspace_id, project_id, id),
    FOREIGN KEY (workspace_id, project_id, cycle_id) REFERENCES cycles(workspace_id, project_id, id),
    status text NOT NULL DEFAULT 'triage' CHECK (status IN ('triage','backlog','todo','in_progress','in_review','done','canceled')),
    priority text NOT NULL DEFAULT 'none' CHECK (priority IN ('urgent','high','medium','low','none')),
    scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    side text CHECK (side IN ('sales','produkt')),
    stand jsonb CHECK (jsonb_typeof(stand)='object' AND stand ?& ARRAY['goal','done','next','where','open']),
    evidence jsonb,
    review_required boolean NOT NULL DEFAULT false,
    due_on date,
    planned_on date,
    expires_at timestamptz,
    position numeric NOT NULL DEFAULT 0,
    CHECK ((status = 'backlog') = (expires_at IS NOT NULL)),
    UNIQUE (workspace_id, number)
);
CREATE INDEX issues_project ON issues(workspace_id, project_id, status, priority, number);
CREATE INDEX issues_assignee ON issues(workspace_id, assignee_id, status);
CREATE INDEX issues_expiry ON issues(expires_at) WHERE expires_at IS NOT NULL;
CREATE INDEX issues_parent ON issues(workspace_id,parent_id);
ALTER TABLE agent_sessions ADD FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id);

CREATE TABLE issue_labels (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    created_at timestamptz NOT NULL DEFAULT now(),
    issue_id uuid NOT NULL,
    label_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id),
    FOREIGN KEY (workspace_id,label_id) REFERENCES labels(workspace_id,id),
    PRIMARY KEY (workspace_id, issue_id, label_id)
);

CREATE TABLE issue_relations (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    from_id uuid NOT NULL,
    to_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,from_id) REFERENCES issues(workspace_id,id),
    FOREIGN KEY (workspace_id,to_id) REFERENCES issues(workspace_id,id),
    relation text NOT NULL CHECK (relation IN ('blocks','relates','duplicate')),
    CHECK (from_id <> to_id AND (relation <> 'relates' OR from_id < to_id)),
    UNIQUE (workspace_id, from_id, to_id, relation)
);
CREATE INDEX relations_reverse ON issue_relations(workspace_id, to_id, relation, from_id);
CREATE UNIQUE INDEX one_canonical_issue ON issue_relations(workspace_id,from_id) WHERE relation='duplicate';

CREATE TABLE comments (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    issue_id uuid NOT NULL,
    author_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id),
    FOREIGN KEY (workspace_id,author_id) REFERENCES actors(workspace_id,id),
    body text NOT NULL,
    evidence jsonb
);
CREATE INDEX comment_order ON comments(workspace_id,issue_id,created_at,id);

CREATE TABLE proposals (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    kind text NOT NULL CHECK (kind IN ('draft','suggestion')),
    target_id uuid NOT NULL,
    base_rev bigint NOT NULL CHECK (base_rev >= 0),
    op text NOT NULL CHECK (op IN ('issue.create','issue.update','page.save')),
    frozen_input jsonb NOT NULL,
    evidence jsonb,
    author_id uuid NOT NULL,
    reviewer_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,author_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,reviewer_id) REFERENCES actors(workspace_id,id),
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','accepted','rejected','expired')),
    expires_at timestamptz NOT NULL
);
CREATE INDEX proposals_due ON proposals(expires_at) WHERE state='pending';
CREATE UNIQUE INDEX pending_draft_id ON proposals(workspace_id,target_id) WHERE kind='draft' AND state='pending';

CREATE TABLE requests (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    kind text NOT NULL CHECK (kind IN ('ask','handoff','takeover','approval','key')),
    requester_id uuid NOT NULL,
    requester_connection_id uuid,
    target_id uuid,
    claimed_by uuid,
    claimant_connection_id uuid,
    parent_id uuid CHECK (parent_id <> id),
    issue_id uuid,
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id),
    FOREIGN KEY (workspace_id,requester_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,target_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,claimed_by) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,parent_id) REFERENCES requests(workspace_id,id),
    FOREIGN KEY (workspace_id,requester_connection_id,requester_id) REFERENCES connections(workspace_id,id,actor_id),
    FOREIGN KEY (workspace_id,claimant_connection_id,claimed_by) REFERENCES connections(workspace_id,id,actor_id),
    state text NOT NULL CHECK (state IN ('pending','open','pending_release','released','fallback','answered','delivered','approved','rejected','expired','withdrawn','revoked')),
    body jsonb NOT NULL,
    sealed_review_digest bytea,
    outcome jsonb,
    deadline timestamptz,
    CHECK (kind <> 'takeover' OR (parent_id IS NOT NULL AND deadline IS NULL))
);
CREATE INDEX request_inbox ON requests(workspace_id,target_id,state,deadline);
CREATE INDEX request_children ON requests(workspace_id,parent_id);
CREATE INDEX request_due ON requests(deadline) WHERE state IN ('pending','open','pending_release','released');

CREATE TABLE request_messages (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    request_id uuid NOT NULL,
    author_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,request_id) REFERENCES requests(workspace_id,id),
    FOREIGN KEY (workspace_id,author_id) REFERENCES actors(workspace_id,id),
    reply jsonb NOT NULL,
    evidence jsonb,
    key_ref jsonb,
    sync_seq bigint NOT NULL CHECK (sync_seq > 0)
);
CREATE INDEX message_order ON request_messages(workspace_id,request_id,sync_seq,id);

CREATE TABLE pages (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    slug text NOT NULL CHECK (slug ~ '^[a-z0-9][a-z0-9/_-]{0,119}$'),
    project_id uuid,
    owner_id uuid NOT NULL,
    author_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,author_id) REFERENCES actors(workspace_id,id),
    scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    purpose text NOT NULL CHECK (purpose IN ('knowledge','procedure')),
    current_rev bigint GENERATED ALWAYS AS (rev) STORED,
    title text NOT NULL,
    markdown text NOT NULL CHECK (octet_length(markdown) <= 262144),
    UNIQUE (workspace_id,slug)
);

CREATE TABLE page_versions (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    page_id uuid NOT NULL,
    rev bigint NOT NULL CHECK (rev > 0),
    title text NOT NULL,
    slug text NOT NULL,
    markdown text NOT NULL CHECK (octet_length(markdown) <= 262144),
    author_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,page_id) REFERENCES pages(workspace_id,id),
    FOREIGN KEY (workspace_id,author_id) REFERENCES actors(workspace_id,id),
    evidence jsonb,
    UNIQUE (workspace_id,page_id,rev)
);

CREATE TABLE page_aliases (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    slug text NOT NULL,
    page_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,page_id) REFERENCES pages(workspace_id,id),
    UNIQUE (workspace_id,slug)
);

-- Keep a reservation for every current and historical name.
CREATE FUNCTION reserve_page_slug() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO page_aliases(workspace_id,slug,page_id) VALUES (NEW.workspace_id,NEW.slug,NEW.id)
    ON CONFLICT (workspace_id,slug) DO NOTHING;
    IF NOT EXISTS (SELECT FROM page_aliases WHERE workspace_id=NEW.workspace_id AND slug=NEW.slug AND page_id=NEW.id) THEN
        RAISE unique_violation USING MESSAGE='page slug already reserved';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER reserve_slug AFTER INSERT OR UPDATE OF slug ON pages
FOR EACH ROW EXECUTE FUNCTION reserve_page_slug();

CREATE TABLE memory_facts (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    page_id uuid NOT NULL,
    author_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,page_id) REFERENCES pages(workspace_id,id),
    FOREIGN KEY (workspace_id,author_id) REFERENCES actors(workspace_id,id),
    text text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('fact','decision','correction','learning','note')),
    source_ref text NOT NULL,
    valid_from timestamptz NOT NULL,
    valid_until timestamptz CHECK (valid_until > valid_from),
    superseded_by uuid CHECK (superseded_by <> id AND valid_until IS NOT NULL),
    UNIQUE (workspace_id,page_id,id),
    FOREIGN KEY (workspace_id,page_id,superseded_by) REFERENCES memory_facts(workspace_id,page_id,id) DEFERRABLE INITIALLY DEFERRED,
    UNIQUE (workspace_id,superseded_by)
);
CREATE INDEX fact_interval ON memory_facts(workspace_id,page_id,valid_from,valid_until);

CREATE TABLE memory_entities (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    kind text NOT NULL CHECK (kind IN ('issue','project','page','fact','actor','comment')),
    object_id uuid NOT NULL,
    display_name text NOT NULL,
    canonical_ref text NOT NULL,
    UNIQUE (workspace_id,kind,object_id)
);
CREATE TABLE memory_edges (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    from_id uuid NOT NULL,
    to_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,from_id) REFERENCES memory_entities(workspace_id,id),
    FOREIGN KEY (workspace_id,to_id) REFERENCES memory_entities(workspace_id,id),
    predicate text NOT NULL,
    source_ref text NOT NULL,
    source_rev bigint NOT NULL CHECK (source_rev > 0),
    UNIQUE (workspace_id,from_id,to_id,predicate,source_ref)
);
CREATE INDEX edge_reverse ON memory_edges(workspace_id,to_id,predicate,from_id);

CREATE TABLE search_documents (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    entity_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,entity_id) REFERENCES memory_entities(workspace_id,id),
    source_rev bigint NOT NULL CHECK (source_rev > 0),
    title text NOT NULL,
    normalized_text text NOT NULL,
    search tsvector GENERATED ALWAYS AS (setweight(to_tsvector('simple',title),'A') || setweight(to_tsvector('simple',normalized_text),'B')) STORED,
    model text,
    content_digest bytea NOT NULL,
    UNIQUE (workspace_id,entity_id,source_rev)
);
CREATE INDEX search_fts ON search_documents USING gin(search);
CREATE INDEX search_trgm ON search_documents USING gin(normalized_text gin_trgm_ops);
CREATE INDEX search_title_trgm ON search_documents USING gin(lower(title) gin_trgm_ops);
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_extension WHERE extname='vector') THEN
        EXECUTE 'ALTER TABLE search_documents ADD COLUMN embedding vector,
                 ADD CHECK (embedding IS NULL OR (model IS NOT NULL AND vector_dims(embedding) BETWEEN 1 AND 4096 AND vector_norm(embedding)>0))';
    END IF;
END $$;

CREATE TABLE key_collections (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    slug text NOT NULL CHECK (slug ~ '^[a-z0-9][a-z0-9-]*$'),
    owner_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    purpose text NOT NULL,
    visible_to uuid[] NOT NULL DEFAULT '{}',
    writers uuid[] NOT NULL DEFAULT '{}',
    approvers uuid[] NOT NULL DEFAULT '{}',
    UNIQUE (workspace_id,slug)
);

CREATE TABLE secrets (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    collection_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,collection_id) REFERENCES key_collections(workspace_id,id),
    name text NOT NULL CHECK (name ~ '^[A-Z_][A-Z_0-9]*$'),
    current_version bigint NOT NULL CHECK (current_version > 0),
    UNIQUE (workspace_id,collection_id,name)
);

CREATE TABLE secret_versions (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    secret_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,secret_id) REFERENCES secrets(workspace_id,id),
    version bigint NOT NULL CHECK (version > 0),
    key_epoch bigint NOT NULL CHECK (key_epoch > 0),
    salt bytea NOT NULL,
    wrapping_nonce bytea NOT NULL CHECK (octet_length(wrapping_nonce)=12),
    wrapped_dek bytea NOT NULL CHECK (octet_length(wrapped_dek)=48),
    data_nonce bytea NOT NULL CHECK (octet_length(data_nonce)=12),
    ciphertext bytea NOT NULL CHECK (octet_length(ciphertext)>=16),
    UNIQUE (workspace_id,secret_id,version)
);

CREATE TABLE actor_public_keys (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    actor_id uuid NOT NULL,
    verified_by uuid,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,verified_by) REFERENCES actors(workspace_id,id),
    fingerprint text NOT NULL,
    public_key text NOT NULL,
    verified_at timestamptz,
    CHECK ((verified_by IS NULL) = (verified_at IS NULL)),
    UNIQUE (workspace_id,actor_id,fingerprint)
);

CREATE TABLE key_batches (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    request_id uuid NOT NULL CHECK (request_id=id),
    FOREIGN KEY (workspace_id,request_id) REFERENCES requests(workspace_id,id),
    caller_connection_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,caller_connection_id) REFERENCES connections(workspace_id,id),
    idempotency_key text NOT NULL CHECK (idempotency_key ~ '^[ -~]{16,128}$'),
    digest bytea NOT NULL,
    refs jsonb NOT NULL CHECK (jsonb_array_length(refs) BETWEEN 1 AND 100),
    target_connection_id uuid NOT NULL,
    target_actor_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,target_connection_id,target_actor_id) REFERENCES connections(workspace_id,id,actor_id),
    issue_id uuid,
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id),
    reason text NOT NULL,
    minutes integer NOT NULL CHECK (minutes IN (15,30,60)),
    deadline timestamptz NOT NULL,
    state text NOT NULL CHECK (state IN ('pending','approved','rejected','expired','revoked')),
    UNIQUE (workspace_id,request_id),
    UNIQUE (workspace_id,caller_connection_id,idempotency_key)
);
CREATE INDEX batch_due ON key_batches(deadline) WHERE state='pending';

CREATE TABLE key_leases (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    batch_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,batch_id) REFERENCES key_batches(workspace_id,id),
    root_id uuid NOT NULL,
    target_connection_id uuid NOT NULL,
    target_actor_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,target_connection_id,target_actor_id) REFERENCES connections(workspace_id,id,actor_id),
    refs jsonb NOT NULL CHECK (jsonb_array_length(refs) BETWEEN 1 AND 100),
    expires_at timestamptz NOT NULL,
    used_at timestamptz,
    revoked_at timestamptz,
    state text NOT NULL DEFAULT 'active' CHECK (state IN ('active','expired','revoked')),
    UNIQUE (workspace_id,batch_id,id),
    FOREIGN KEY (workspace_id,batch_id,root_id) REFERENCES key_leases(workspace_id,batch_id,id)
);
CREATE UNIQUE INDEX lease_target ON key_leases(workspace_id,root_id,target_connection_id) WHERE state='active' AND revoked_at IS NULL;
CREATE UNIQUE INDEX lease_root ON key_leases(workspace_id,batch_id) WHERE root_id=id;
CREATE INDEX lease_expiry ON key_leases(expires_at) WHERE state='active';

CREATE TABLE one_use_secrets (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    request_id uuid NOT NULL,
    recipient_connection_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,request_id) REFERENCES requests(workspace_id,id),
    FOREIGN KEY (workspace_id,recipient_connection_id) REFERENCES connections(workspace_id,id),
    key_epoch bigint NOT NULL CHECK (key_epoch > 0),
    salt bytea NOT NULL,
    wrapping_nonce bytea NOT NULL CHECK (octet_length(wrapping_nonce)=12),
    wrapped_dek bytea CHECK (octet_length(wrapped_dek)=48),
    data_nonce bytea NOT NULL CHECK (octet_length(data_nonce)=12),
    ciphertext bytea CHECK (octet_length(ciphertext)>=16),
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz,
    revoked_at timestamptz,
    CHECK ((wrapped_dek IS NULL) = (ciphertext IS NULL)),
    CHECK ((consumed_at IS NULL AND revoked_at IS NULL) = (wrapped_dek IS NOT NULL)),
    UNIQUE (workspace_id,request_id)
);

CREATE TABLE connectors (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    provider text NOT NULL CHECK (provider IN ('github','slack')),
    external_account_id text NOT NULL,
    config jsonb NOT NULL CHECK (config ? 'type' AND config->>'type'=provider),
    credential_handle text NOT NULL,
    enabled boolean NOT NULL DEFAULT false
);

CREATE TABLE connector_deliveries (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    connector_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,connector_id) REFERENCES connectors(workspace_id,id),
    delivery_id text NOT NULL,
    body_digest bytea NOT NULL,
    received_at timestamptz NOT NULL DEFAULT now(),
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','processing','processed','failed','ignored')),
    safe_payload jsonb NOT NULL,
    UNIQUE (workspace_id,connector_id,delivery_id)
);

CREATE TABLE pr_links (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    connector_id uuid NOT NULL,
    repo_id text NOT NULL,
    pr_number bigint NOT NULL CHECK (pr_number BETWEEN 1 AND 4294967295),
    issue_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,connector_id) REFERENCES connectors(workspace_id,id),
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id),
    state text NOT NULL CHECK (state IN ('open','closed','merged')),
    url text NOT NULL,
    head_sha text NOT NULL,
    provider_updated_at timestamptz NOT NULL,
    UNIQUE (workspace_id,connector_id,repo_id,pr_number,issue_id)
);

CREATE TABLE notification_outbox (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    event_id uuid NOT NULL,
    connector_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,event_id) REFERENCES audit_events(workspace_id,id),
    FOREIGN KEY (workspace_id,connector_id) REFERENCES connectors(workspace_id,id),
    destination text NOT NULL,
    template_args jsonb NOT NULL,
    available_at timestamptz NOT NULL DEFAULT now(),
    claim_until timestamptz,
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','claimed','sent','failed','parked','canceled')),
    provider_receipt text,
    UNIQUE (workspace_id,event_id,connector_id,destination)
);
CREATE INDEX outbox_due ON notification_outbox(available_at,claim_until) WHERE status IN ('pending','claimed');

CREATE TABLE migration_map (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    source_instance text NOT NULL,
    source_table text NOT NULL,
    source_id text NOT NULL,
    target_ref text NOT NULL,
    digest bytea NOT NULL,
    imported_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (workspace_id,source_instance,source_table,source_id)
);

