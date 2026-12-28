SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- When an issue was handed in for review. What was in review before this release has no such moment
-- and gets no card, so nobody's inbox fills up with old work. The next move into review sets it.
ALTER TABLE issues ADD COLUMN review_at timestamptz;
CREATE INDEX issues_handed_in ON issues(workspace_id) WHERE review_at IS NOT NULL AND archived_at IS NULL;
