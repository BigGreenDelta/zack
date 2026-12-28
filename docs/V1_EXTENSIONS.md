# Importing the extended v1 schema

Use the full `migrate-v1` command on a consistent backup with a role that can read
every source row. Keep that backup. Start with a dry run and check `blockers`
before applying. The contacts and repair commands cannot migrate this extension.
The ordinary v1 schema uses its original importer.

Extended v1 creates its workspace identity on first vault use. For an empty
`key_workspace` with no encrypted versions, the importer derives a stable ID
from the first workspace owner. Use the same source backup for retries. A vault
with encrypted versions still requires its original identity.

V2 projects are workspace-wide. A project must be shared with Everyone at its
nearest level with settings, and any agent with its own project list must also
have access. An absent grant is closed. A restricted project stops the whole
import. The report identifies affected projects, pages, tasks and comments by ID.
Do not open a project just to get past this check.

The full report counts each extension table, including empty ones. The archive is
`legacy_records`, readable in the database by human workspace owners or, where
specified, one human. The normal archive redaction applies. It has no app screen.
These records grant no access, start no jobs and send no messages.
Look in `tables` for rows with destination `legacy_records` and in `excluded` for
omissions. On a repeat, previously archived rows count as `unchanged`. The
additional `task#key` and `task#number` counts measure spellings, not source rows.

| V1 table | Destination and reason |
| --- | --- |
| ours_agent_alias | Archive old handle reservations |
| ours_agent_project | Archive agent grants after checking access |
| ours_agent_rules | Archive the rules as text |
| ours_agent_set | Archive which agents had limits after checking access |
| ours_chore | Archive job requests and results without resuming leases |
| ours_chore_access | Archive the request for its person |
| ours_chore_agent | Archive worker settings |
| ours_chore_pick | Archive project order |
| ours_connection_cli | Leave out obsolete client versions tied to old sessions |
| ours_deleted_project | Archive the former parent |
| ours_file_ref | Archive which rows referred to files. File bytes travel separately |
| ours_group | Archive group names |
| ours_group_member | Archive membership |
| ours_group_project | Archive project settings after checking access |
| ours_inbox_setting | Archive preferences for their person |
| ours_line | Leave out the connector credential |
| ours_line_agent | Leave out delivery cursors for the retired connection |
| ours_line_file | Leave out expiring transfer buffers |
| ours_line_work | Leave out transient chat requests and delivery state |
| ours_prefix_claim | Archive all reservations and use them to resolve old keys |
| ours_project_grouping | Archive board layout |
| ours_project_prefix | Archive current prefixes |
| ours_sign_in_name | Leave out device labels tied to old sessions |
| ours_task_field | Archive field definitions |
| ours_task_field_value | Archive field values |
| ours_task_number | Archive every reservation and map every surviving task spelling |
| ours_telegram_code | Leave out login codes |
| ours_telegram_link | Archive the link settings for their person without reconnecting |
| ours_text_draft | Leave out unpublished collaborative buffers with no equivalent audience |
| ours_token_limit | Leave out temporary permissions and the corresponding API tokens |

In `migration_map`, look up `task#number` with the old decimal workspace number
or `task#key` with the complete key. Scope both lookups to the imported workspace
and source instance. A target is an issue or, for an unaccepted draft, its proposal.
Keep all prefix claims for each numbering project, including renamed prefixes
and reservations from before a move. A deleted task has only its reservation.
Always check the reader's current access to the target before showing a match.

The sample in `crates/zack-core/tests/fixtures/v1_extensions.sql` runs after
both v1 migration chains on an empty database. It exercises the original prefix
triggers. Issue 1 keeps `P1-1`, `ALPHA-1`, `P2-58` and `Z-1` together.
