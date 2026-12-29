SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- Whose yeses released the keys. `key_yeses` also has those that were void by then, and what counted
-- stays true when one of them leaves the team later.
ALTER TABLE key_batches ADD COLUMN agreed uuid[];
