SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- When the sweep archived a project. Only such a one comes back by itself.
ALTER TABLE projects ADD COLUMN quiet_at timestamptz;
-- The two weeks start when a project came here, whatever date an import gave it.
ALTER TABLE projects ADD COLUMN quiet_from timestamptz NOT NULL DEFAULT now();
