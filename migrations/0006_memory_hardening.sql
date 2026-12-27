-- Versions, names, facts and relations keep the audience they were written for.
-- Reads need that audience and the current one, so publishing a page never
-- publishes what was recorded about it while it was private.
ALTER TABLE page_versions
    ADD COLUMN IF NOT EXISTS scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    ADD COLUMN IF NOT EXISTS owner_id uuid;
ALTER TABLE page_aliases
    ADD COLUMN IF NOT EXISTS scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    ADD COLUMN IF NOT EXISTS owner_id uuid;
ALTER TABLE memory_facts
    ADD COLUMN IF NOT EXISTS scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    ADD COLUMN IF NOT EXISTS owner_id uuid;
-- owner_id is the one human who may read a private edge. source_at is the time of
-- the supporting revision, which rewriting the edge does not change.
ALTER TABLE memory_edges
    ADD COLUMN IF NOT EXISTS scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    ADD COLUMN IF NOT EXISTS owner_id uuid,
    ADD COLUMN IF NOT EXISTS source_at timestamptz;

-- The backfill crosses tenants. Forced row security would hide every row from an
-- owner that is not a superuser, so it is lifted until the end of this transaction.
DO $$ DECLARE t text; BEGIN
    FOREACH t IN ARRAY ARRAY['actors','pages','page_versions','page_aliases','issues','comments',
                             'memory_facts','memory_entities','memory_edges'] LOOP
        EXECUTE format('ALTER TABLE %I NO FORCE ROW LEVEL SECURITY',t);
    END LOOP;
END $$;

-- Aliases first: a stored wiki reference may also name a page by its id.
CREATE OR REPLACE FUNCTION canonical_ref_0006(workspace uuid, ref text) RETURNS text LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN ref LIKE 'wiki:%' THEN 'page:'||coalesce(
            (SELECT a.page_id FROM page_aliases a WHERE a.workspace_id=workspace AND a.slug=substr(ref,6)),
            (SELECT p.id FROM pages p WHERE p.workspace_id=workspace AND substr(ref,6) IN (p.id::text,replace(p.id::text,'-',''))))
        WHEN ref ~ '^(Z|ZCK)-[0-9]+$' THEN 'issue:'||
            (SELECT i.id FROM issues i WHERE i.workspace_id=workspace AND i.number=split_part(ref,'-',2)::numeric)
        ELSE ref END
$$;

-- Rows without an owner have not been filled yet. A second run changes nothing.
UPDATE page_versions v SET scope=p.scope,owner_id=p.owner_id,
    evidence=CASE WHEN canonical_ref_0006(v.workspace_id,v.evidence->>'source_ref') IS NULL THEN v.evidence
        ELSE jsonb_set(v.evidence,'{source_ref}',to_jsonb(canonical_ref_0006(v.workspace_id,v.evidence->>'source_ref'))) END
    FROM pages p WHERE v.owner_id IS NULL AND p.workspace_id=v.workspace_id AND p.id=v.page_id;
-- A fact whose source cannot be identified stays with the owner of its page.
UPDATE memory_facts f SET owner_id=p.owner_id,
    scope=CASE WHEN canonical_ref_0006(f.workspace_id,f.source_ref) IS NULL THEN 'private' ELSE p.scope END,
    source_ref=coalesce(canonical_ref_0006(f.workspace_id,f.source_ref),f.source_ref)
    FROM pages p WHERE f.owner_id IS NULL AND p.workspace_id=f.workspace_id AND p.id=f.page_id;
UPDATE page_aliases a SET scope=p.scope,owner_id=p.owner_id
    FROM pages p WHERE a.owner_id IS NULL AND p.workspace_id=a.workspace_id AND p.id=a.page_id;
DROP FUNCTION canonical_ref_0006(uuid,text);

-- A link derived from text is as private as the name it uses. Any other edge is
-- private when one of its ends or its source is.
WITH closed AS (
    SELECT workspace_id,'page:'||id AS ref,owner_id FROM pages WHERE scope='private'
    UNION ALL
    SELECT f.workspace_id,'fact:'||f.id,f.owner_id FROM memory_facts f WHERE f.scope='private'
    UNION ALL
    SELECT i.workspace_id,r.ref,CASE WHEN a.kind='agent' THEN a.owner_id ELSE a.id END
        FROM issues i JOIN actors a ON a.workspace_id=i.workspace_id AND a.id=i.creator_id
        CROSS JOIN LATERAL (SELECT 'issue:'||i.id AS ref UNION ALL
            SELECT 'comment:'||c.id FROM comments c WHERE c.workspace_id=i.workspace_id AND c.issue_id=i.id) r
        WHERE i.scope='private'
), narrowed AS (
    SELECT DISTINCT ON (e.workspace_id,e.id) e.workspace_id,e.id,c.owner_id FROM memory_edges e
    JOIN memory_entities a ON a.workspace_id=e.workspace_id AND a.id=e.from_id
    JOIN memory_entities b ON b.workspace_id=e.workspace_id AND b.id=e.to_id
    JOIN closed c ON c.workspace_id=e.workspace_id AND CASE WHEN e.predicate='wikilink'
        THEN b.kind='page' AND c.ref=b.canonical_ref
        ELSE c.ref IN (a.canonical_ref,b.canonical_ref,e.source_ref) END
    WHERE e.source_at IS NULL ORDER BY e.workspace_id,e.id,c.ref
)
UPDATE memory_edges e SET scope='private',owner_id=n.owner_id
    FROM narrowed n WHERE n.workspace_id=e.workspace_id AND n.id=e.id;
UPDATE memory_edges e SET source_at=coalesce(
        (SELECT v.created_at FROM page_versions v WHERE v.workspace_id=e.workspace_id AND 'page:'||v.page_id=e.source_ref AND v.rev=e.source_rev),
        e.updated_at)
    WHERE e.source_at IS NULL;
SET CONSTRAINTS ALL IMMEDIATE;

ALTER TABLE page_versions ALTER COLUMN owner_id SET NOT NULL,
    DROP CONSTRAINT IF EXISTS page_versions_owner_fkey,
    ADD CONSTRAINT page_versions_owner_fkey FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id);
ALTER TABLE page_aliases ALTER COLUMN owner_id SET NOT NULL,
    DROP CONSTRAINT IF EXISTS page_aliases_owner_fkey,
    ADD CONSTRAINT page_aliases_owner_fkey FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id);
-- Visibility checks compare sources by id, so a shared fact cannot store another form.
ALTER TABLE memory_facts ALTER COLUMN owner_id SET NOT NULL,
    DROP CONSTRAINT IF EXISTS memory_facts_owner_fkey,
    ADD CONSTRAINT memory_facts_owner_fkey FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    DROP CONSTRAINT IF EXISTS memory_facts_source_check,
    ADD CONSTRAINT memory_facts_source_check CHECK (scope='private' OR source_ref !~ '^(wiki:|Z-|ZCK-)');
ALTER TABLE memory_edges
    ALTER COLUMN source_at SET NOT NULL,
    ALTER COLUMN source_at SET DEFAULT now(),
    DROP CONSTRAINT IF EXISTS memory_edges_owner_fkey,
    ADD CONSTRAINT memory_edges_owner_fkey FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    DROP CONSTRAINT IF EXISTS memory_edges_owner_check,
    ADD CONSTRAINT memory_edges_owner_check CHECK ((scope='private')=(owner_id IS NOT NULL)),
    DROP CONSTRAINT IF EXISTS memory_edges_workspace_id_from_id_to_id_predicate_source_re_key;
-- A private edge must not get in the way of the same edge between shared objects.
CREATE UNIQUE INDEX IF NOT EXISTS edge_identity ON memory_edges
    (workspace_id,from_id,to_id,predicate,source_ref,owner_id) NULLS NOT DISTINCT;

-- Shared names are unique in the workspace, private names per owner. Nobody can
-- find another member's private name by trying to take it. Aliases hold the reservations.
ALTER TABLE pages DROP CONSTRAINT IF EXISTS pages_workspace_id_slug_key;
CREATE UNIQUE INDEX IF NOT EXISTS page_slug_shared ON pages(workspace_id,slug) WHERE scope='workspace';
ALTER TABLE page_aliases DROP CONSTRAINT IF EXISTS page_aliases_workspace_id_slug_key;
CREATE UNIQUE INDEX IF NOT EXISTS alias_shared ON page_aliases(workspace_id,slug) WHERE scope='workspace';
CREATE UNIQUE INDEX IF NOT EXISTS alias_private ON page_aliases(workspace_id,owner_id,slug) WHERE scope='private';
CREATE INDEX IF NOT EXISTS alias_slug ON page_aliases(workspace_id,slug);
CREATE INDEX IF NOT EXISTS alias_page ON page_aliases(workspace_id,page_id);

-- Every writer gets the audience of the page, including imports that do not know it.
CREATE OR REPLACE FUNCTION inherit_page_audience() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    page record;
BEGIN
    SELECT p.scope,p.owner_id INTO page FROM pages p WHERE p.workspace_id=NEW.workspace_id AND p.id=NEW.page_id;
    NEW.owner_id := page.owner_id;
    IF page.scope='private' THEN
        NEW.scope := 'private';
    END IF;
    RETURN NEW;
END $$;
DROP TRIGGER IF EXISTS inherit_audience ON page_versions;
CREATE TRIGGER inherit_audience BEFORE INSERT ON page_versions
    FOR EACH ROW EXECUTE FUNCTION inherit_page_audience();
DROP TRIGGER IF EXISTS inherit_audience ON page_aliases;
CREATE TRIGGER inherit_audience BEFORE INSERT ON page_aliases
    FOR EACH ROW EXECUTE FUNCTION inherit_page_audience();
DROP TRIGGER IF EXISTS inherit_audience ON memory_facts;
CREATE TRIGGER inherit_audience BEFORE INSERT ON memory_facts
    FOR EACH ROW EXECUTE FUNCTION inherit_page_audience();

-- Keep a reservation for every current and historical name. A private name becomes
-- shared when its page is shared under it, and never turns private again.
CREATE OR REPLACE FUNCTION reserve_page_slug() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    held text;
BEGIN
    SELECT scope INTO held FROM page_aliases
        WHERE workspace_id=NEW.workspace_id AND slug=NEW.slug AND page_id=NEW.id;
    IF held='workspace' OR held=NEW.scope THEN
        RETURN NEW;
    END IF;
    IF EXISTS (SELECT FROM page_aliases WHERE workspace_id=NEW.workspace_id AND slug=NEW.slug
               AND scope='workspace' AND page_id<>NEW.id) THEN
        RAISE unique_violation USING MESSAGE='page slug already reserved';
    END IF;
    IF held IS NULL THEN
        INSERT INTO page_aliases(workspace_id,slug,page_id) VALUES (NEW.workspace_id,NEW.slug,NEW.id);
    ELSE
        UPDATE page_aliases SET scope='workspace'
            WHERE workspace_id=NEW.workspace_id AND slug=NEW.slug AND page_id=NEW.id;
    END IF;
    RETURN NEW;
END $$;
DROP TRIGGER IF EXISTS reserve_slug ON pages;
CREATE TRIGGER reserve_slug AFTER INSERT OR UPDATE OF slug,scope ON pages
    FOR EACH ROW EXECUTE FUNCTION reserve_page_slug();

DO $$ DECLARE t text; BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT UPDATE (scope) ON page_aliases TO zack_runtime;
    END IF;
    FOREACH t IN ARRAY ARRAY['actors','pages','page_versions','page_aliases','issues','comments',
                             'memory_facts','memory_entities','memory_edges'] LOOP
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
    END LOOP;
END $$;
