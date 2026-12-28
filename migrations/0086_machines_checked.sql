SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Apart from 0085, so that no write waits while the old rows are read.
ALTER TABLE auth_challenges VALIDATE CONSTRAINT auth_challenges_kind_check;
