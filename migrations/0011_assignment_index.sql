-- An issue write has the issue as its first audit subject. Keep completion
-- lookup proportional to that issue's assignments, even under forced RLS.
CREATE INDEX audit_issue_assignment ON audit_events(workspace_id,(subjects[1]),sync_seq DESC)
    WHERE safe_changes @> '[{"field":"assignee"}]'::jsonb;
