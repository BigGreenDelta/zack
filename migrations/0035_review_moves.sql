-- The review card names who moved an issue to review and whose proof it is. Keep that lookup
-- proportional to the moves of one issue, even under forced RLS.
CREATE INDEX audit_issue_moves ON audit_events(workspace_id,(subjects[1]),sync_seq DESC)
    WHERE safe_changes @> '[{"field":"status"}]'::jsonb;
CREATE INDEX issues_in_review ON issues(workspace_id) WHERE status='in_review' AND archived_at IS NULL;
