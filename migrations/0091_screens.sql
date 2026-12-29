SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- The screen of a computer, as the computer itself says it: whether agents may ask for it, and the one that asks or
-- has it. `zack_proto::screen::Screen`. See docs/SCREENS.md.
ALTER TABLE machines ADD COLUMN screen jsonb;
-- The turn that somebody told to stop. The computer ends it and says so in `screen`.
ALTER TABLE machines ADD COLUMN screen_stop uuid;
-- The last that agents wanted and did there: a list of `zack_proto::screen::Did`. For the person of this computer and
-- nobody else, so it is not in the audit, which a workspace shares. Never the job.
ALTER TABLE machines ADD COLUMN screen_log jsonb;
