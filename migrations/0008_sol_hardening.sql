-- 0006 gave every row it found the audience its page had on that day. For what was
-- recorded before the current version of the page, that is a guess: the page may have
-- been private then. Such rows go back to one owner. The published version and its name
-- stay as they are.
--
-- audience_verified is false for the rows held back here and true for all others. It is
-- null only until this file has judged a row, so a second run changes nothing. New rows
-- record their audience when they are written and start out true.
ALTER TABLE page_versions ADD COLUMN IF NOT EXISTS audience_verified boolean;
ALTER TABLE page_aliases ADD COLUMN IF NOT EXISTS audience_verified boolean;
ALTER TABLE memory_facts ADD COLUMN IF NOT EXISTS audience_verified boolean;
ALTER TABLE memory_edges ADD COLUMN IF NOT EXISTS audience_verified boolean;

-- This crosses tenants. Forced row security would hide every row from an owner that is
-- not a superuser, so it is lifted until the end of this transaction.
DO $$ DECLARE t text; BEGIN
    FOREACH t IN ARRAY ARRAY['workspaces','actors','pages','page_versions','page_aliases','issues','comments',
                             'memory_facts','memory_entities','memory_edges'] LOOP
        EXECUTE format('ALTER TABLE %I NO FORCE ROW LEVEL SECURITY',t);
    END LOOP;
END $$;

DO $$
DECLARE
    -- Rows written after 0006 have an exact audience. Without its installation time,
    -- nothing proves that a row is one of them.
    recorded timestamptz;
BEGIN
    IF NOT EXISTS (SELECT FROM page_versions WHERE audience_verified IS NULL)
        AND NOT EXISTS (SELECT FROM page_aliases WHERE audience_verified IS NULL)
        AND NOT EXISTS (SELECT FROM memory_facts WHERE audience_verified IS NULL)
        AND NOT EXISTS (SELECT FROM memory_edges WHERE audience_verified IS NULL) THEN
        RETURN;
    END IF;
    IF to_regclass('_sqlx_migrations') IS NOT NULL THEN
        -- The time is that of the start. A writer may have come in before the tables were locked.
        EXECUTE 'SELECT installed_on+greatest(execution_time,0)/1000*interval ''1 microsecond''
                 FROM _sqlx_migrations WHERE version=6' INTO recorded;
    END IF;
    recorded := coalesce(recorded,'infinity');

    UPDATE page_versions v SET scope='private',owner_id=p.owner_id,audience_verified=false
        FROM pages p WHERE v.audience_verified IS NULL AND v.scope='workspace' AND v.created_at<recorded
        AND p.workspace_id=v.workspace_id AND p.id=v.page_id AND v.rev<p.current_rev;

    -- An owner has a private name once. Where another page of theirs already holds it,
    -- the old reservation has nothing left to protect.
    DELETE FROM page_aliases a USING pages p
        WHERE a.audience_verified IS NULL AND a.scope='workspace' AND a.created_at<recorded
        AND p.workspace_id=a.workspace_id AND p.id=a.page_id AND a.slug<>p.slug
        AND EXISTS (SELECT FROM page_aliases o WHERE o.workspace_id=a.workspace_id AND o.slug=a.slug
            AND o.scope='private' AND o.owner_id=p.owner_id);
    UPDATE page_aliases a SET scope='private',owner_id=p.owner_id,audience_verified=false
        FROM pages p WHERE a.audience_verified IS NULL AND a.scope='workspace' AND a.created_at<recorded
        AND p.workspace_id=a.workspace_id AND p.id=a.page_id AND a.slug<>p.slug;

    -- A fact recorded since the current version was published had readers from the start.
    -- Its source did too: a shared page never accepted a private one.
    UPDATE memory_facts f SET scope='private',owner_id=p.owner_id,audience_verified=false
        FROM pages p LEFT JOIN page_versions v ON v.workspace_id=p.workspace_id AND v.page_id=p.id AND v.rev=p.current_rev
        WHERE f.audience_verified IS NULL AND f.scope='workspace' AND f.created_at<recorded
        AND p.workspace_id=f.workspace_id AND p.id=f.page_id AND f.created_at<coalesce(v.created_at,p.updated_at);

    -- The same for a relation and both of its ends. A fact counts as its page, a comment
    -- as its issue. When the ends belong to different people nobody can tell whose secret
    -- it was, so nobody reads it until someone links them again.
    CREATE TEMP TABLE unproven_0008 ON COMMIT DROP AS
        SELECT e.workspace_id,e.id,array_agg(DISTINCT x.owner_id) AS owners FROM memory_edges e
        JOIN memory_entities n ON n.workspace_id=e.workspace_id AND n.id IN (e.from_id,e.to_id)
        LEFT JOIN memory_facts f ON n.kind='fact' AND f.workspace_id=n.workspace_id AND f.id=n.object_id
        LEFT JOIN comments c ON n.kind='comment' AND c.workspace_id=n.workspace_id AND c.id=n.object_id
        CROSS JOIN LATERAL (
            SELECT p.owner_id,coalesce(v.created_at,p.updated_at) AS since FROM pages p
                LEFT JOIN page_versions v ON v.workspace_id=p.workspace_id AND v.page_id=p.id AND v.rev=p.current_rev
                WHERE n.kind IN ('page','fact') AND p.workspace_id=n.workspace_id AND p.id=coalesce(f.page_id,n.object_id)
            UNION ALL
            SELECT CASE WHEN a.kind='agent' THEN a.owner_id ELSE a.id END,i.updated_at FROM issues i
                JOIN actors a ON a.workspace_id=i.workspace_id AND a.id=i.creator_id
                WHERE n.kind IN ('issue','comment') AND i.workspace_id=n.workspace_id
                AND i.id=coalesce(c.issue_id,n.object_id) AND i.rev>1
        ) x
        WHERE e.audience_verified IS NULL AND e.scope='workspace' AND e.predicate<>'wikilink'
        AND e.created_at<recorded AND e.created_at<x.since
        GROUP BY e.workspace_id,e.id;
    -- Text links follow the current text, whatever their age. They only have to go when
    -- the text reaches the page by a name that was just withdrawn. Saving the text again
    -- derives them anew.
    INSERT INTO unproven_0008
        SELECT e.workspace_id,e.id,ARRAY[p.owner_id] FROM memory_edges e
        JOIN memory_entities b ON b.workspace_id=e.workspace_id AND b.id=e.to_id AND b.kind='page'
        JOIN pages p ON p.workspace_id=e.workspace_id AND p.id=b.object_id
        JOIN memory_entities n ON n.workspace_id=e.workspace_id AND n.id=e.from_id
        CROSS JOIN LATERAL (
            SELECT s.markdown AS body FROM pages s WHERE n.kind='page' AND s.workspace_id=n.workspace_id AND s.id=n.object_id
            UNION ALL
            SELECT concat_ws(' ',i.body,i.stand::text) FROM issues i WHERE n.kind='issue' AND i.workspace_id=n.workspace_id AND i.id=n.object_id
            UNION ALL
            SELECT c.body FROM comments c WHERE n.kind='comment' AND c.workspace_id=n.workspace_id AND c.id=n.object_id
        ) t
        WHERE e.scope='workspace' AND e.predicate='wikilink'
        AND EXISTS (SELECT FROM page_aliases a WHERE a.workspace_id=p.workspace_id AND a.page_id=p.id AND NOT a.audience_verified)
        AND NOT EXISTS (SELECT FROM page_aliases a CROSS JOIN unnest(ARRAY['[[',':']) l CROSS JOIN unnest(ARRAY[']]','|','\|']) r
            WHERE a.workspace_id=p.workspace_id AND a.page_id=p.id AND a.scope='workspace' AND strpos(t.body,l||a.slug||r)>0);
    DELETE FROM memory_edges e USING unproven_0008 u
        WHERE u.workspace_id=e.workspace_id AND u.id=e.id
        AND EXISTS (SELECT FROM memory_edges o WHERE o.workspace_id=e.workspace_id AND o.from_id=e.from_id AND o.to_id=e.to_id
            AND o.predicate=e.predicate AND o.source_ref=e.source_ref AND o.owner_id=u.owners[1]);
    UPDATE memory_edges e SET scope='private',owner_id=u.owners[1],audience_verified=false,
        archived_at=CASE WHEN cardinality(u.owners)>1 THEN coalesce(e.archived_at,now()) ELSE e.archived_at END
        FROM unproven_0008 u WHERE u.workspace_id=e.workspace_id AND u.id=e.id;
    DROP TABLE unproven_0008;

    -- Replicas and cursors made before this still hold what was withdrawn.
    UPDATE workspaces w SET access_epoch=access_epoch+1 WHERE w.id IN (
        SELECT workspace_id FROM page_versions WHERE NOT audience_verified
        UNION SELECT workspace_id FROM page_aliases WHERE NOT audience_verified
        UNION SELECT workspace_id FROM memory_facts WHERE NOT audience_verified
        UNION SELECT workspace_id FROM memory_edges WHERE NOT audience_verified);

    UPDATE page_versions SET audience_verified=true WHERE audience_verified IS NULL;
    UPDATE page_aliases SET audience_verified=true WHERE audience_verified IS NULL;
    UPDATE memory_facts SET audience_verified=true WHERE audience_verified IS NULL;
    UPDATE memory_edges SET audience_verified=true WHERE audience_verified IS NULL;
END $$;
SET CONSTRAINTS ALL IMMEDIATE;

ALTER TABLE page_versions ALTER COLUMN audience_verified SET DEFAULT true, ALTER COLUMN audience_verified SET NOT NULL;
ALTER TABLE page_aliases ALTER COLUMN audience_verified SET DEFAULT true, ALTER COLUMN audience_verified SET NOT NULL;
ALTER TABLE memory_facts ALTER COLUMN audience_verified SET DEFAULT true, ALTER COLUMN audience_verified SET NOT NULL;
ALTER TABLE memory_edges ALTER COLUMN audience_verified SET DEFAULT true, ALTER COLUMN audience_verified SET NOT NULL;

-- As in 0006. Sharing a page under a withdrawn name also settles the audience of the name.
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
        UPDATE page_aliases SET scope='workspace',audience_verified=true
            WHERE workspace_id=NEW.workspace_id AND slug=NEW.slug AND page_id=NEW.id;
    END IF;
    RETURN NEW;
END $$;

DO $$ DECLARE t text; BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT UPDATE (audience_verified) ON page_aliases TO zack_runtime;
    END IF;
    FOREACH t IN ARRAY ARRAY['workspaces','actors','pages','page_versions','page_aliases','issues','comments',
                             'memory_facts','memory_entities','memory_edges'] LOOP
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
    END LOOP;
END $$;
