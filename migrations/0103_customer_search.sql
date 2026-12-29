SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Widen the existing check. Every previously allowed entity is still valid.
ALTER TABLE memory_entities
    -- squawk-ignore ban-drop-constraint
    DROP CONSTRAINT memory_entities_kind_check,
    ADD CONSTRAINT memory_entities_kind_check
        CHECK (kind IN ('issue','project','page','fact','actor','comment','contact','company','deal','contact_note')) NOT VALID;

-- Use the same text for the mention index and the live search projection.
CREATE FUNCTION zack_customer_text(k contacts) RETURNS text LANGUAGE sql STABLE AS $$
    SELECT concat_ws(E'\n',k.company,k.email,k.phone,k.role,k.website,k.next_step,array_to_string(k.emails,' '),
        k.mobile,k.linkedin,k.address,k.zip,k.city,k.country,k.lifecycle,k.lead,k.fields::text)
$$;
CREATE FUNCTION zack_customer_text(k companies) RETURNS text LANGUAGE sql STABLE AS $$
    SELECT concat_ws(E'\n',k.domain,array_to_string(k.domains,' '),k.phone,k.website,k.linkedin,k.industry,
        k.size,k.address,k.zip,k.city,k.country,k.about,k.lifecycle,k.lead,k.fields::text)
$$;
CREATE FUNCTION zack_customer_text(k deals) RETURNS text LANGUAGE sql STABLE AS $$
    SELECT concat_ws(E'\n',k.cents,k.currency,k.close_on,k.priority,k.kind,k.next,k.about,k.reason,k.fields::text)
$$;
CREATE FUNCTION zack_customer_text(n contact_notes) RETURNS text LANGUAGE sql STABLE AS $$
    SELECT CASE WHEN n.archived_at IS NOT NULL THEN '' ELSE
        concat_ws(E'\n',n.title,n.text,array_to_string(n.attendees,', '),n.outcome,n.sender,array_to_string(n.receivers,', ')) END
$$;

-- A note owns its text, including mentions. Never read or rewrite its siblings.
CREATE OR REPLACE FUNCTION zack_index_contact() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    body text;
    entity text := CASE TG_TABLE_NAME WHEN 'contacts' THEN 'contact' WHEN 'companies' THEN 'company'
                              WHEN 'deals' THEN 'deal' ELSE 'contact_note' END;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        DELETE FROM link_mentions WHERE workspace_id=OLD.workspace_id AND kind=entity AND object_id=OLD.id;
    END IF;
    IF TG_OP='DELETE' THEN RETURN OLD; END IF;
    body := zack_customer_text(NEW);
    IF strpos(body,'[[')>0 THEN
        INSERT INTO link_mentions SELECT NEW.workspace_id,entity,NEW.id,zack_mentions(body);
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER index_company AFTER INSERT OR UPDATE OR DELETE ON companies
    FOR EACH ROW EXECUTE FUNCTION zack_index_contact();
CREATE TRIGGER index_deal AFTER INSERT OR UPDATE OR DELETE ON deals
    FOR EACH ROW EXECUTE FUNCTION zack_index_contact();

-- The first two triggers already exist from 0015. Mark each searchable row by its own revision.
DO $$ DECLARE source record; BEGIN
    FOR source IN SELECT * FROM (VALUES ('contacts','contact'),('companies','company'),
        ('deals','deal'),('contact_notes','contact_note')) AS sources(t,k) LOOP
        EXECUTE format('CREATE TRIGGER mark_search_source AFTER INSERT OR UPDATE OF rev OR DELETE ON %I
            FOR EACH ROW EXECUTE FUNCTION zack_search_source(%L)',source.t,source.k);
    END LOOP;
END $$;

-- Old notes and bulk imports did not pass through the ordinary note writer. Give them
-- the same independent search document without loading the timeline or resolving a parent.
-- As in index::refresh, the title is in the body and the digest starts with the empty title.
CREATE FUNCTION zack_note_document(n contact_notes) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    entity uuid;
    body text := zack_customer_text(n);
BEGIN
    INSERT INTO memory_entities(workspace_id,kind,object_id,display_name,canonical_ref)
        VALUES (n.workspace_id,'contact_note',n.id,left(coalesce(n.title,n.text),180),'contact_note:'||n.id)
        ON CONFLICT (workspace_id,kind,object_id) DO UPDATE SET display_name=EXCLUDED.display_name
        RETURNING id INTO entity;
    DELETE FROM search_documents WHERE workspace_id=n.workspace_id AND entity_id=entity;
    INSERT INTO search_documents(workspace_id,entity_id,source_rev,title,normalized_text,content_digest)
        VALUES (n.workspace_id,entity,n.rev,'',lower(regexp_replace(normalize(body),'\s+',' ','g')),
                sha256(decode('00','hex')||convert_to(body,'UTF8')));
END $$;
CREATE FUNCTION zack_imported_note() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM zack_note_document(NEW);
    RETURN NEW;
END $$;
-- Runs after mark_search_source, so the document marks the new revision complete.
CREATE TRIGGER search_imported_note AFTER INSERT OR UPDATE OF rev ON contact_notes
    FOR EACH ROW WHEN (NEW.source IS NOT NULL) EXECUTE FUNCTION zack_imported_note();

-- Existing documents can contain a whole timeline. Retire only derived data. Until refresh,
-- the search uses the live text of each pending row, with the same visibility as a fresh document.
ALTER TABLE contacts NO FORCE ROW LEVEL SECURITY;
DO $$ DECLARE tenant uuid; BEGIN
    FOR tenant IN SELECT DISTINCT workspace_id FROM contacts LOOP
        PERFORM set_config('zack.workspace_id',tenant::text,true);
        DELETE FROM search_documents d USING memory_entities e
            WHERE e.workspace_id=tenant AND e.kind='contact' AND d.workspace_id=tenant AND d.entity_id=e.id;
        DELETE FROM link_mentions WHERE workspace_id=tenant AND kind='contact';
        INSERT INTO link_mentions
            SELECT tenant,kind,id,zack_mentions(body) FROM (
                SELECT 'contact' AS kind,id,zack_customer_text(k) AS body FROM contacts k WHERE workspace_id=tenant
                UNION ALL SELECT 'contact_note',id,zack_customer_text(n) FROM contact_notes n WHERE workspace_id=tenant
            ) texts WHERE strpos(body,'[[')>0;
        INSERT INTO search_sources(workspace_id,kind,object_id,rev)
            SELECT tenant,'contact_note',id,rev FROM contact_notes WHERE workspace_id=tenant
            ON CONFLICT (workspace_id,kind,object_id) DO UPDATE SET rev=EXCLUDED.rev;
        PERFORM zack_note_document(n) FROM contact_notes n WHERE workspace_id=tenant;
    END LOOP;
END $$;
ALTER TABLE contacts FORCE ROW LEVEL SECURITY;

-- Whole titles can match at 30% overlap. A passage needs 35%. Keeping title
-- grams separately means a frequent mail suffix alone need not fetch the
-- full document at the lower threshold.
CREATE OR REPLACE FUNCTION zack_search_terms(d search_documents) RETURNS SETOF text
LANGUAGE sql STABLE AS $$
    SELECT 'w' || word FROM unnest(tsvector_to_array(d.ts_multi)) word
    UNION SELECT 'w' || word FROM unnest(tsvector_to_array(d.search)) word
    UNION SELECT 't' || gram FROM unnest(show_trgm(lower(d.title)||' '||d.normalized_text)) gram
    UNION SELECT 'h' || gram FROM unnest(show_trgm(lower(d.title))) gram
$$;

ALTER TABLE search_sources NO FORCE ROW LEVEL SECURITY;
DO $$ DECLARE tenant uuid; BEGIN
    FOR tenant IN SELECT DISTINCT workspace_id FROM search_sources LOOP
        PERFORM set_config('zack.workspace_id',tenant::text,true);
        INSERT INTO search_postings
            SELECT tenant,d.id,'h'||unnest(show_trgm(lower(d.title)))
            FROM search_documents d WHERE d.workspace_id=tenant AND d.title<>'';
    END LOOP;
END $$;
ALTER TABLE search_sources FORCE ROW LEVEL SECURITY;
