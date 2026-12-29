SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- Part of the fact itself, with the same audience and immutable after insertion.
ALTER TABLE memory_facts ADD COLUMN source text, ADD COLUMN quote text;

-- No review is implied for existing pages or old versions.
ALTER TABLE pages ADD COLUMN review jsonb;
ALTER TABLE page_versions ADD COLUMN review jsonb;
