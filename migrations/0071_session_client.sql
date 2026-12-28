-- Which tool a session runs in, as its program says, and when the session was last at work. The
-- word names a logo. It is not from a fixed list, so a new tool needs no migration.
SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';
ALTER TABLE agent_sessions
    ADD COLUMN client text CHECK (client ~ '^[a-z0-9][a-z0-9._-]{0,39}$'),
    ADD COLUMN used_at timestamptz NOT NULL DEFAULT now();
