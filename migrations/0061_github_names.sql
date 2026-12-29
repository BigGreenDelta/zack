SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';

-- A link that `Z-12` in a branch name or title made, and whether a merge finishes that issue.
-- `attached_seq` is where the history of the workspace stood when the pull request began to ask for
-- that. Whoever sets the status after it has the last word. Links from a reviewed comment have none.
ALTER TABLE pr_links
    ADD COLUMN by_name boolean NOT NULL DEFAULT false,
    ADD COLUMN closes boolean NOT NULL DEFAULT false,
    ADD COLUMN attached_seq bigint;
-- The newest report about each pull request, so that a late older one cannot bring back a title
-- that was changed since. Nothing follows a merge. No title and no branch name is stored.
CREATE TABLE github_pulls (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    repo_id bigint NOT NULL,
    number bigint NOT NULL CHECK (number BETWEEN 1 AND 4294967295),
    PRIMARY KEY (workspace_id,repo_id,number),
    reported_at timestamptz NOT NULL,
    merged boolean NOT NULL DEFAULT false
);
ALTER TABLE github_pulls ENABLE ROW LEVEL SECURITY;
ALTER TABLE github_pulls FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON github_pulls
    USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace());
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON github_pulls TO zack_runtime;
    END IF;
END $$;

-- Each check run and each reviewer's latest decision belongs to a head commit.
-- Only provider IDs, timestamps and states are kept, never output or review text.
ALTER TABLE pr_links
    ADD COLUMN checks jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN reviews jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN draft boolean NOT NULL DEFAULT false;

ALTER TABLE github_apps ADD COLUMN can_comment boolean NOT NULL DEFAULT false;
-- Consent belongs to one particular binding revision. A rebind always starts closed.
ALTER TABLE github_repositories ADD COLUMN comments_rev bigint;

-- Imports stay linked by number across renames and retries. GitHub shares the number
-- space between issues and pull requests.
CREATE TABLE github_issues (
    workspace_id uuid NOT NULL,
    repo_id bigint NOT NULL,
    number bigint NOT NULL CHECK (number > 0),
    issue_id uuid NOT NULL,
    PRIMARY KEY (workspace_id,repo_id,number),
    FOREIGN KEY (workspace_id,repo_id) REFERENCES github_repositories(workspace_id,repo_id),
    FOREIGN KEY (workspace_id,issue_id) REFERENCES issues(workspace_id,id)
);
ALTER TABLE github_issues ENABLE ROW LEVEL SECURITY;
ALTER TABLE github_issues FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON github_issues
    USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace());
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON github_issues TO zack_runtime;
    END IF;
END $$;

-- The author chooses a single destination for an outgoing comment. A second click
-- cannot publish it twice. Incoming comments cannot be sent back.
ALTER TABLE comments ADD COLUMN github_origin text;
