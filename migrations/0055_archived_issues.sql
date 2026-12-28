SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- An archived issue stays in every replica and can come back. One whose creation was undone is gone
-- for good, and so is everything that was archived before this.
ALTER TABLE issues ADD COLUMN withdrawn boolean NOT NULL DEFAULT false;
ALTER TABLE issues NO FORCE ROW LEVEL SECURITY;
UPDATE issues SET withdrawn=true WHERE archived_at IS NOT NULL;
ALTER TABLE issues FORCE ROW LEVEL SECURITY;
