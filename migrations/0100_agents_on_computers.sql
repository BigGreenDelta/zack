SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Agents work on a computer only after a person allowed it there. See docs/ROAD.md.
ALTER TABLE machines
    -- What it says itself. Nobody can switch this on from here.
    ADD COLUMN agents_allowed boolean NOT NULL DEFAULT false,
    -- When it was told to let no agents in any more. Empty once it did so.
    ADD COLUMN agents_asked_at timestamptz;
