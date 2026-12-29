SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- The order that a person sets by hand. issues.position has been there since 0001, and nothing used it.
-- Zero means that nobody moved the issue, then its number is its place.
CREATE INDEX issues_by_hand ON issues(workspace_id,position) WHERE position<>0;

-- A saved view has a picture and says how its issues are grouped, sorted and shown.
ALTER TABLE saved_views ADD COLUMN icon text;
ALTER TABLE saved_views ADD COLUMN display jsonb;
ALTER TABLE saved_views ADD CONSTRAINT saved_view_icon CHECK (length(icon) BETWEEN 1 AND 40) NOT VALID;
ALTER TABLE saved_views VALIDATE CONSTRAINT saved_view_icon;
ALTER TABLE saved_views ADD CONSTRAINT saved_view_display CHECK (jsonb_typeof(display)='object') NOT VALID;
ALTER TABLE saved_views VALIDATE CONSTRAINT saved_view_display;
