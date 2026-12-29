SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- A copied address is not a grant. NULL keeps the old reader for earlier imports
-- whose original links are unknown. An empty list has no live readers.
ALTER TABLE files ADD COLUMN IF NOT EXISTS import_links text[];

-- Existing rows meet the wider limits. Enforce them on new writes without
-- rescanning the archive. A page must fit the live limit to return.
DO $$ BEGIN
    IF NOT EXISTS (SELECT FROM pg_constraint WHERE conrelid='pages'::regclass AND conname='pages_markdown_size') THEN
        ALTER TABLE pages ADD CONSTRAINT pages_markdown_size
            CHECK (octet_length(markdown) <= CASE WHEN archived_at IS NULL THEN 262144 ELSE 1048576 END) NOT VALID;
    END IF;
    IF NOT EXISTS (SELECT FROM pg_constraint WHERE conrelid='page_versions'::regclass AND conname='page_versions_markdown_size') THEN
        ALTER TABLE page_versions ADD CONSTRAINT page_versions_markdown_size
            CHECK (octet_length(markdown) <= 1048576) NOT VALID;
    END IF;
    IF NOT EXISTS (SELECT FROM pg_constraint WHERE conrelid='proposals'::regclass AND conname='proposals_deadline') THEN
        ALTER TABLE proposals ADD CONSTRAINT proposals_deadline
            CHECK (expires_at IS NOT NULL OR (kind='draft' AND op='issue.create')) NOT VALID;
    END IF;
END $$;
-- squawk-ignore ban-drop-constraint
ALTER TABLE pages DROP CONSTRAINT IF EXISTS pages_markdown_check;
-- squawk-ignore ban-drop-constraint
ALTER TABLE page_versions DROP CONSTRAINT IF EXISTS page_versions_markdown_check;
-- squawk-ignore ban-drop-not-null
ALTER TABLE proposals ALTER COLUMN expires_at DROP NOT NULL;

-- The migration login has no personal connection. A non-superuser table
-- owner also needs to check tombstones before writing a new chat.
DO $$ DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['saved_chats','deleted_saved_sessions','saved_citations'] LOOP
        IF NOT EXISTS (SELECT FROM pg_policy WHERE polrelid=t::regclass AND polname='import_read') THEN
            EXECUTE format('CREATE POLICY import_read ON %I FOR SELECT TO CURRENT_USER
                USING (workspace_id=zack_current_workspace() AND zack_current_actor() IS NULL)',t);
        END IF;
        IF t <> 'deleted_saved_sessions' AND NOT EXISTS (
            SELECT FROM pg_policy WHERE polrelid=t::regclass AND polname='import_write'
        ) THEN
            EXECUTE format('CREATE POLICY import_write ON %I FOR INSERT TO CURRENT_USER
                WITH CHECK (workspace_id=zack_current_workspace() AND zack_current_actor() IS NULL)',t);
        END IF;
    END LOOP;
END $$;
