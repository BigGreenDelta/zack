-- When the agent that asked read the answer. The list in agent_sessions is short, this stays.
SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';
ALTER TABLE requests ADD COLUMN read_at timestamptz;
