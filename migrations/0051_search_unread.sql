SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- A passage counts only for exactly the text the model read, with the title it borrowed from
-- its issue or page. The digest says which text that was and is compared by every search.
-- `search_unread` lists what the model still has to read. Triggers fill it in the transaction
-- that writes the text. Rows without a digest are read again when the server starts.
DO $$ BEGIN
    IF to_regclass('search_passages') IS NULL THEN
        RETURN;
    END IF;
    ALTER TABLE search_passages ADD COLUMN digest bytea;
    CREATE INDEX search_passages_blank ON search_passages(workspace_id,document_id) WHERE embedding IS NULL;
    CREATE TABLE search_unread (
        workspace_id uuid NOT NULL,
        document_id uuid NOT NULL,
        since timestamptz NOT NULL,
        PRIMARY KEY (workspace_id,document_id),
        FOREIGN KEY (workspace_id,document_id) REFERENCES search_documents(workspace_id,id) ON DELETE CASCADE
    );
    ALTER TABLE search_unread ENABLE ROW LEVEL SECURITY;
    ALTER TABLE search_unread FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON search_unread USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON search_unread TO zack_runtime;
    END IF;

    -- New text is a new document. One that was skipped, because its record was ahead of it, comes
    -- back with its next revision. Names of people are never read by the model.
    CREATE FUNCTION zack_search_unread() RETURNS trigger LANGUAGE plpgsql AS $f$
    BEGIN
        IF TG_OP='UPDATE' AND EXISTS (SELECT FROM search_passages
            WHERE workspace_id=NEW.workspace_id AND document_id=NEW.id) THEN
            RETURN NULL;
        END IF;
        INSERT INTO search_unread SELECT NEW.workspace_id,NEW.id,clock_timestamp() FROM memory_entities e
            WHERE e.workspace_id=NEW.workspace_id AND e.id=NEW.entity_id AND e.kind<>'actor'
            ON CONFLICT (workspace_id,document_id) DO UPDATE SET since=EXCLUDED.since;
        RETURN NULL;
    END $f$;
    CREATE TRIGGER mark_unread AFTER INSERT OR UPDATE OF source_rev ON search_documents
        FOR EACH ROW EXECUTE FUNCTION zack_search_unread();

    -- Comments and facts are read together with the title of their issue or page.
    CREATE FUNCTION zack_search_renamed() RETURNS trigger LANGUAGE plpgsql AS $f$
    BEGIN
        INSERT INTO search_unread SELECT NEW.workspace_id,d.id,clock_timestamp() FROM (
            SELECT 'comment' AS kind,id FROM comments WHERE TG_TABLE_NAME='issues' AND workspace_id=NEW.workspace_id AND issue_id=NEW.id
            UNION ALL
            SELECT 'fact',id FROM memory_facts WHERE TG_TABLE_NAME='pages' AND workspace_id=NEW.workspace_id AND page_id=NEW.id
        ) o JOIN memory_entities e ON e.workspace_id=NEW.workspace_id AND e.kind=o.kind AND e.object_id=o.id
            JOIN search_documents d ON d.workspace_id=NEW.workspace_id AND d.entity_id=e.id
            ON CONFLICT (workspace_id,document_id) DO UPDATE SET since=EXCLUDED.since;
        RETURN NULL;
    END $f$;
    CREATE TRIGGER mark_renamed AFTER UPDATE OF title ON issues
        FOR EACH ROW WHEN (OLD.title IS DISTINCT FROM NEW.title) EXECUTE FUNCTION zack_search_renamed();
    CREATE TRIGGER mark_renamed AFTER UPDATE OF title ON pages
        FOR EACH ROW WHEN (OLD.title IS DISTINCT FROM NEW.title) EXECUTE FUNCTION zack_search_renamed();
END $$;
