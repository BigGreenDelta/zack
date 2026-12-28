SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- Who may reach what from here: one row is one pass. No row, no way.
CREATE TABLE passes (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    object_kind text NOT NULL CHECK (object_kind IN ('machine','visit','service','shelf','screen')),
    object_id uuid NOT NULL,
    -- Only this part of the object: a file, a program, a set of tools. Empty is all of it.
    scope_ref text CHECK (length(scope_ref) BETWEEN 1 AND 500),
    -- A person comes with their agents. A role comes with the roles above it.
    to_kind text NOT NULL CHECK (to_kind IN ('everyone','role','person','agent')),
    to_role text CHECK (to_role IN ('owner','admin','member')),
    CHECK ((to_kind='role') = (to_role IS NOT NULL)),
    to_actor uuid,
    CHECK ((to_kind IN ('person','agent')) = (to_actor IS NOT NULL)),
    FOREIGN KEY (workspace_id,to_actor) REFERENCES actors(workspace_id,id),
    -- With "ask" somebody sees only the name of the object and may ask for more.
    level text NOT NULL CHECK (level IN ('ask','look','work')),
    -- Empty is for ever. The computer of somebody else and a screen are never open for that long.
    until timestamptz,
    CHECK (until IS NOT NULL OR object_kind NOT IN ('visit','screen')),
    -- The pass is for this issue and ends with it.
    issue_id uuid,
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id),
    -- Somebody gave on what they have themself. It never goes further than that, and ends with it.
    parent_id uuid CHECK (parent_id<>id),
    FOREIGN KEY (workspace_id,parent_id) REFERENCES passes(workspace_id,id),
    given_by uuid NOT NULL,
    FOREIGN KEY (workspace_id,given_by) REFERENCES actors(workspace_id,id),
    -- What the person read when they said yes.
    decision text NOT NULL CHECK (length(decision) BETWEEN 1 AND 2000),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    ended_at timestamptz,
    -- Empty when nobody ended it by hand.
    ended_by uuid,
    CHECK (ended_by IS NULL OR ended_at IS NOT NULL),
    FOREIGN KEY (workspace_id,ended_by) REFERENCES actors(workspace_id,id)
);
-- One pass of a level for one object to one receiver, and one more for each part and issue. Giving it again
-- replaces it. A wider one for an hour leaves the narrower one alone.
CREATE UNIQUE INDEX passes_open
    ON passes(workspace_id,object_kind,object_id,scope_ref,to_kind,to_role,to_actor,level,issue_id)
    NULLS NOT DISTINCT WHERE ended_at IS NULL;
CREATE INDEX passes_issue ON passes(workspace_id,issue_id) WHERE ended_at IS NULL AND issue_id IS NOT NULL;
CREATE INDEX passes_parent ON passes(workspace_id,parent_id) WHERE ended_at IS NULL AND parent_id IS NOT NULL;
-- Every use of a pass: who, what kind, from, to. Never what was read, said or done.
CREATE TABLE pass_uses (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    pass_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,pass_id) REFERENCES passes(workspace_id,id),
    actor_id uuid NOT NULL,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id),
    what text NOT NULL CHECK (what ~ '^[a-z][a-z_]{0,31}$'),
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- Stays empty when the server stopped in between.
    ended_at timestamptz CHECK (ended_at >= started_at)
);
CREATE INDEX pass_uses_pass ON pass_uses(workspace_id,pass_id,started_at DESC);
ALTER TABLE passes ENABLE ROW LEVEL SECURITY;
ALTER TABLE passes FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON passes
    USING (workspace_id=zack_current_workspace())
    WITH CHECK (workspace_id=zack_current_workspace());
ALTER TABLE pass_uses ENABLE ROW LEVEL SECURITY;
ALTER TABLE pass_uses FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON pass_uses
    USING (workspace_id=zack_current_workspace())
    WITH CHECK (workspace_id=zack_current_workspace());
-- Whether this pass lets this actor through right now. The person of an agent has to be here as
-- well, and whoever gave the pass. They still need to have what they gave on.
CREATE FUNCTION zack_pass_opens(p passes,actor uuid) RETURNS boolean LANGUAGE plpgsql STABLE AS $$ BEGIN
    RETURN p.ended_at IS NULL AND (p.until IS NULL OR p.until>clock_timestamp()) AND EXISTS(
        SELECT FROM actors a
        JOIN actors h ON h.workspace_id=a.workspace_id
          AND h.id=CASE a.kind WHEN 'human' THEN a.id ELSE a.owner_id END
        JOIN actors g ON g.workspace_id=a.workspace_id AND g.id=p.given_by
        WHERE a.workspace_id=p.workspace_id AND a.id=actor AND a.enabled AND a.archived_at IS NULL
          AND h.kind='human' AND h.enabled AND h.archived_at IS NULL
          AND g.kind='human' AND g.enabled AND g.archived_at IS NULL
          AND CASE p.to_kind
                WHEN 'everyone' THEN true
                WHEN 'role' THEN array_position(ARRAY['owner','admin','member'],h.role)
                              <= array_position(ARRAY['owner','admin','member'],p.to_role)
                WHEN 'person' THEN p.to_actor=h.id
                WHEN 'agent' THEN p.to_actor=a.id AND a.kind='agent'
                ELSE false END)
      AND (p.parent_id IS NULL OR EXISTS(
        SELECT FROM passes q WHERE q.workspace_id=p.workspace_id AND q.id=p.parent_id
          AND zack_pass_opens(q,p.given_by)));
END $$;
CREATE FUNCTION zack_end_given_on() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    UPDATE passes SET ended_at=NEW.ended_at,ended_by=NEW.ended_by
        WHERE workspace_id=NEW.workspace_id AND parent_id=NEW.id AND ended_at IS NULL;
    RETURN NULL;
END $$;
CREATE TRIGGER end_given_on AFTER UPDATE OF ended_at ON passes
    FOR EACH ROW WHEN (OLD.ended_at IS NULL AND NEW.ended_at IS NOT NULL) EXECUTE FUNCTION zack_end_given_on();
-- Opening the issue again does not bring its passes back.
CREATE FUNCTION zack_end_issue_passes() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    UPDATE passes SET ended_at=clock_timestamp()
        WHERE workspace_id=NEW.workspace_id AND issue_id=NEW.id AND ended_at IS NULL;
    RETURN NULL;
END $$;
CREATE TRIGGER end_passes AFTER UPDATE OF status,archived_at ON issues
    FOR EACH ROW WHEN (NEW.status IN ('done','canceled') OR NEW.archived_at IS NOT NULL)
    EXECUTE FUNCTION zack_end_issue_passes();
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        -- A pass ends. It never changes and never goes away.
        GRANT SELECT,INSERT,UPDATE (ended_at,ended_by) ON passes TO zack_runtime;
        GRANT SELECT,INSERT,UPDATE (ended_at) ON pass_uses TO zack_runtime;
    END IF;
END $$;
