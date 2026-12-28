SET LOCAL lock_timeout = '2s';
-- Restoring an older archive may already have added this column before startup.
ALTER TABLE workspaces ADD COLUMN IF NOT EXISTS restores bigint NOT NULL DEFAULT 0;
