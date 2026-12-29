SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- How the account of an agent on this computer is: at a limit until then, or without a sign-in. The
-- computer says so, and a time that is over counts as free.
ALTER TABLE connections ADD COLUMN limited_until timestamptz;
ALTER TABLE connections ADD COLUMN signed_out boolean NOT NULL DEFAULT false;
-- Its person allowed that work which stops at a limit goes to another agent of theirs.
ALTER TABLE connections ADD COLUMN passes_on boolean NOT NULL DEFAULT false;
