-- What became of answers in the session that waited for them. Newest last, a short list.
SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';
ALTER TABLE agent_sessions
    ADD COLUMN receipts jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(receipts) = 'array');
