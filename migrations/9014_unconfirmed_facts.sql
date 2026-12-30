SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- Only a fact awaiting review on import has this fingerprint. An ordinary
-- private fact can be read by a delegate. These stay with the person.
ALTER TABLE memory_facts ADD COLUMN IF NOT EXISTS unconfirmed_digest bytea;
