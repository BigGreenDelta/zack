SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- Short passages of every search document with their vectors, filled in the background
-- by the server's own model. They go with their document, so text that is gone has none.
-- Nothing reads them without the audience check on the object they belong to.
DO $$ BEGIN
    IF NOT EXISTS (SELECT FROM pg_extension WHERE extname='vector') THEN
        RETURN;
    END IF;
    CREATE TABLE search_passages (
        workspace_id uuid NOT NULL,
        document_id uuid NOT NULL,
        ordinal integer NOT NULL CHECK (ordinal >= 0),
        model text NOT NULL,
        content text NOT NULL,
        -- NULL marks a document without words, so it is not tried again.
        embedding vector,
        PRIMARY KEY (workspace_id,document_id,ordinal),
        FOREIGN KEY (workspace_id,document_id) REFERENCES search_documents(workspace_id,id) ON DELETE CASCADE
    );
    -- The nearest passages are found by an exact scan. Vectors stay in the row.
    ALTER TABLE search_passages ALTER COLUMN embedding SET STORAGE PLAIN;
    ALTER TABLE search_passages ENABLE ROW LEVEL SECURITY;
    ALTER TABLE search_passages FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON search_passages USING (workspace_id=zack_current_workspace())
        WITH CHECK (workspace_id=zack_current_workspace());
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON search_passages TO zack_runtime;
    END IF;
END $$;
