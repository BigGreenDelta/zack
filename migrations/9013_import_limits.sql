SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- The old checks already imply the new ones. Enforce them on writes without rescanning history.
-- Keep large v1 archives intact. A page must still fit the live limit to return.
ALTER TABLE pages ADD CONSTRAINT pages_markdown_size
    CHECK (octet_length(markdown) <= CASE WHEN archived_at IS NULL THEN 262144 ELSE 1048576 END) NOT VALID;
ALTER TABLE page_versions ADD CONSTRAINT page_versions_markdown_size
    CHECK (octet_length(markdown) <= 1048576) NOT VALID;
-- squawk-ignore ban-drop-constraint
ALTER TABLE pages DROP CONSTRAINT pages_markdown_check;
-- squawk-ignore ban-drop-constraint
ALTER TABLE page_versions DROP CONSTRAINT page_versions_markdown_check;

-- Only v1 issue drafts may arrive without a deadline. New proposals still get seven days.
-- The proposal API still supplies a timestamp to older clients.
-- squawk-ignore ban-drop-not-null
ALTER TABLE proposals ALTER COLUMN expires_at DROP NOT NULL;
ALTER TABLE proposals ADD CONSTRAINT proposals_deadline
    CHECK (expires_at IS NOT NULL OR (kind='draft' AND op='issue.create')) NOT VALID;
