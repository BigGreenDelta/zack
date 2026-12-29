SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- What an agent does right now, for its own person. Never part of its replica row, and written
-- without a new revision, so nobody else learns that it changed. The server checks verb and length.
ALTER TABLE agent_sessions ADD COLUMN doing_verb text;
ALTER TABLE agent_sessions ADD COLUMN doing_object text;
-- When the record of the session last grew.
ALTER TABLE agent_sessions ADD COLUMN sign_at timestamptz;
