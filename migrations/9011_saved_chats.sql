SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- The original stays as it was. Only the filing result changes.
CREATE TABLE saved_chats (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    owner_id uuid NOT NULL,
    actor_id uuid NOT NULL,
    app text NOT NULL,
    session text NOT NULL,
    part integer NOT NULL CHECK (part > 0),
    digest bytea NOT NULL,
    title text NOT NULL,
    folder text,
    started_at timestamptz,
    ended_at timestamptz,
    note text,
    transcript text NOT NULL,
    urgent boolean NOT NULL DEFAULT false,
    state text NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting','filed','skipped','failed')),
    result text,
    page_ids uuid[] NOT NULL DEFAULT '{}',
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    UNIQUE (workspace_id,owner_id,session,part,digest),
    CHECK (started_at <= ended_at)
);
CREATE INDEX saved_newest ON saved_chats(workspace_id,owner_id,created_at DESC,id DESC);

-- The same agent can have two installations with different grants. The operation
-- sets its connection for this transaction only. Nothing else sees these rows.
ALTER TABLE saved_chats ENABLE ROW LEVEL SECURITY;
ALTER TABLE saved_chats FORCE ROW LEVEL SECURITY;
CREATE POLICY reader ON saved_chats USING (
    workspace_id=zack_current_workspace() AND EXISTS (
        SELECT FROM connections c JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.actor_id
        JOIN actors o ON o.workspace_id=a.workspace_id AND o.id=saved_chats.owner_id
        WHERE c.workspace_id=saved_chats.workspace_id AND c.actor_id=zack_current_actor()
          AND c.id=nullif(current_setting('zack.saved_connection',true),'')::uuid
          AND c.revoked_at IS NULL AND c.archived_at IS NULL
          AND a.enabled AND a.archived_at IS NULL
          AND o.kind='human' AND o.enabled AND o.archived_at IS NULL
          AND (a.id=o.id OR (a.kind='agent' AND a.owner_id=o.id AND 'private'=ANY(c.scopes)))));

DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE (state,result,page_ids,rev,updated_at) ON saved_chats TO zack_runtime;
    END IF;
END $$;
