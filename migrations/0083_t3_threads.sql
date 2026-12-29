SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- The thread of T3 Code that a session works in, for the link that its person gets. NULL for every other
-- session.
ALTER TABLE agent_sessions ADD COLUMN t3 jsonb;
