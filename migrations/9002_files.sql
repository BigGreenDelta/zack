SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Existing files keep their one bytea. New transfers put the first part there and
-- append bounded rows, so even the database never assembles a large upload.
ALTER TABLE files
    ADD COLUMN upload_connection uuid,
    ADD COLUMN received integer CHECK (received >= size),
    ADD COLUMN complete boolean NOT NULL DEFAULT true,
    ADD COLUMN parents text[] NOT NULL DEFAULT '{}';

CREATE TABLE file_parts (
    workspace_id uuid NOT NULL,
    file_id uuid NOT NULL,
    start_at integer NOT NULL CHECK (start_at > 0),
    data bytea NOT NULL CHECK (octet_length(data) BETWEEN 1 AND 196608),
    PRIMARY KEY (workspace_id,file_id,start_at),
    FOREIGN KEY (workspace_id,file_id) REFERENCES files(workspace_id,id) ON DELETE CASCADE
);
ALTER TABLE file_parts ENABLE ROW LEVEL SECURITY;
ALTER TABLE file_parts FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON file_parts USING (workspace_id=zack_current_workspace())
    WITH CHECK (workspace_id=zack_current_workspace());
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT ON file_parts TO zack_runtime;
    END IF;
END $$;

-- A link copied later must not grant access. Remember only where the importer
-- saw it. The current text and the reader's rights are checked again on every read.
CREATE FUNCTION zack_imported_parents(ws uuid, file_id uuid) RETURNS text[]
LANGUAGE sql STABLE AS $$
    SELECT ARRAY(
        SELECT ref FROM (
        SELECT 'issue:'||id AS ref FROM issues WHERE workspace_id=ws AND strpos(body,'/api/v1/files/'||file_id)>0
        UNION ALL
        SELECT 'comment:'||id FROM comments WHERE workspace_id=ws AND strpos(body,'/api/v1/files/'||file_id)>0
        UNION ALL
        SELECT 'page:'||id FROM pages WHERE workspace_id=ws AND strpos(markdown,'/api/v1/files/'||file_id)>0
        UNION ALL
        SELECT 'proposal:'||id FROM proposals WHERE workspace_id=ws AND op='issue.create' AND state='pending'
            AND strpos(frozen_input#>>'{fields,body}','/api/v1/files/'||file_id)>0
        ) candidates WHERE EXISTS (
            SELECT FROM migration_map m WHERE m.workspace_id=ws AND m.target_ref=candidates.ref
        )
    )
$$;
ALTER TABLE migration_map NO FORCE ROW LEVEL SECURITY;
ALTER TABLE files NO FORCE ROW LEVEL SECURITY;
ALTER TABLE issues NO FORCE ROW LEVEL SECURITY;
ALTER TABLE comments NO FORCE ROW LEVEL SECURITY;
ALTER TABLE pages NO FORCE ROW LEVEL SECURITY;
ALTER TABLE proposals NO FORCE ROW LEVEL SECURITY;
UPDATE files SET parents=zack_imported_parents(workspace_id,id)
    WHERE deleted_at IS NULL AND NOT owner_only;
ALTER TABLE proposals FORCE ROW LEVEL SECURITY;
ALTER TABLE pages FORCE ROW LEVEL SECURITY;
ALTER TABLE comments FORCE ROW LEVEL SECURITY;
ALTER TABLE issues FORCE ROW LEVEL SECURITY;
ALTER TABLE files FORCE ROW LEVEL SECURITY;
ALTER TABLE migration_map FORCE ROW LEVEL SECURITY;

-- Removing a link also removes the permission. A later editor who knows
-- an old URL cannot bring the file back by pasting it into the same page.
CREATE FUNCTION zack_detach_files() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    ref text := TG_ARGV[0]||':'||OLD.id;
    before_text text;
    after_text text;
BEGIN
    IF TG_ARGV[0]='page' THEN
        before_text := OLD.markdown;
        after_text := NEW.markdown;
    ELSE
        before_text := OLD.body;
        after_text := NEW.body;
    END IF;
    IF strpos(before_text,'/api/v1/files/')>0 THEN
        UPDATE files SET parents=array_remove(parents,ref)
        WHERE workspace_id=OLD.workspace_id AND ref=ANY(parents)
          AND strpos(coalesce(after_text,''),'/api/v1/files/'||id)=0;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER detach_files AFTER UPDATE OF markdown ON pages
    FOR EACH ROW EXECUTE FUNCTION zack_detach_files('page');
CREATE TRIGGER detach_files AFTER UPDATE OF body ON issues
    FOR EACH ROW EXECUTE FUNCTION zack_detach_files('issue');
CREATE TRIGGER detach_files AFTER UPDATE OF body ON comments
    FOR EACH ROW EXECUTE FUNCTION zack_detach_files('comment');
