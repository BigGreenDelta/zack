SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- A copied address is not a grant. NULL keeps the old reader for earlier imports
-- whose original links are unknown. An empty list has no live readers.
ALTER TABLE files ADD COLUMN IF NOT EXISTS import_links text[];
