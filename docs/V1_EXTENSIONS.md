# Importing the extended v1 schema

Use the full `migrate-v1` command on a consistent backup with a role that can read
every source row. Keep that backup. Start with a dry run and check `blockers`
before applying. The contacts and repair commands cannot migrate this extension.
The ordinary v1 schema uses its original importer.

Extended v1 creates its workspace identity on first vault use. For an empty
`key_workspace` with no encrypted versions, the importer derives a stable ID
from the first workspace owner. Use the same source backup for retries. A vault
with encrypted versions still requires its original identity. Include the target
database in the dry run. If v1 has since created a vault identity, the importer
checks for the earlier derived workspace and stops before creating a second one.

## Who gains access

V2 shares each project across the workspace. The importer checks each enabled
person and agent. It stops if anyone would go from no access or view to edit.
Each affected project has one line in `blockers` with its ID, counts of tasks,
pages and comments, and the actor IDs and access changes. Do not open a project
just to get past this check.

- V1 uses the nearest project with any group settings, up to ten ancestors.
  Those settings replace the parent's. Without settings, only workspace owners
  and their unrestricted agents have access.
- A person gets the highest grant among Everyone and their groups. Admin includes
  edit. An agent inherits its person's access. An agent with its own list is
  also limited by the nearest grant on that list, or has no access if none matches.
- Agents with their own lists also gain the ability to change records outside
  projects. The report lists this separately, even for agents with edit access
  everywhere. Requiring approval still lets an agent comment.

On a repeat or contacts import, preview with the target. For projects receiving
new rows, the importer also checks people enabled only in v2. They get Everyone's
v1 grant, even if they had a group before being disabled. Agents follow their
person. V2 owners and their agents already have full workspace access.
An exact repeat adds no rows to expose.

When more than one person is enabled, the report warns once that members with
Edit in v1 can rename and archive projects in v2. This warning does not stop the import.

If everyone enabled can already edit, a restriction on Everyone gives a warning
in `notes`. People invited later will be able to see and edit those projects.
Review the warnings before inviting anyone. For events tied to a deleted restricted
project, only human workspace owners who were already in the audience can read
the archived event. If no eligible reader remains, the report counts the omission.

## Saved chats

The full import keeps a transcript when its creator is a person or their agent
and any filing job names that same person. It requires the v1 fast-save marker
or a filing job with chat session and part metadata and no other origin.
Meetings, other documents and unverified sources follow the restricted archive
rules. Use the original v1 backup even if an earlier run archived the sources.

The `saved_chats` report counts original parts by app and filing state. Unknown
app names are grouped under `other` to keep free text out of the report.
`archive_only` counts sources left to the archive by reason. With a target,
`deleted_in_v2` counts parts suppressed by an owner's deletion. Identical uploads
keep one copy and both addresses. `tables.source` counts addresses, including
duplicates. A repeat leaves the current filing result untouched.

Older single saves without a session use `source:<id>` and part 1. The importer
uses explicit message times or the CLI's UTC header. A save time alone says
nothing about when the conversation happened. Active jobs become waiting,
failed and obsolete jobs become failed. Completed saves with accepted or
pending citations become filed. The rest of the completed saves become skipped.
Only visible pages appear in a chat. New imports leave transcript history and
the filing job's request and answer out of the archive. Earlier archive records
remain unchanged.

## What stays behind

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
| ours_chore | Archive jobs without resuming leases. Omit private chat requests and answers |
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
| ours_text_draft | Leave out unpublished shared drafts. The report lists target kinds and IDs in `notes` without the draft text |
| ours_token_limit | Leave out temporary permissions and the corresponding API tokens |

In `migration_map`, look up `task#number` with the old decimal workspace number
or `task#key` with the complete key. Scope both lookups to the imported workspace
and source instance. A target is an issue or, for an unaccepted draft, its proposal.
Keep all prefix claims for each numbering project, including renamed prefixes
and reservations from before a move. A deleted task has only its reservation.
Changing a project's current prefix in v1 after the first import blocks repeat imports.
Always check the reader's current access to the target before showing a match.

The sample in `crates/zack-core/tests/fixtures/v1_extensions.sql` runs after
both v1 migration chains on an empty database. It exercises the original prefix
triggers. Issue 1 keeps `P1-1`, `ALPHA-1`, `P2-58` and `Z-1` together.
