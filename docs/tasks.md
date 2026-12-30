# Tasks, inbox and review

<!-- operations: task comment suggestion inbox run sweep tag routine todo field -->

Start with `task.next` for unblocked work assigned to you. Search with `search`
or browse `task.list`. Narrow it with `mine`, `assignee`, `blocked` (tasks with a blocker, or with open tasks linked as blocking them: `blockedBy`), `creatorKind` (`human` for tasks a person made, `agent` for tasks an agent noted) and `statuses`, and order it with `sort` (`priority` is the default, `due` puts undated tasks last, `changed` is the last change first). Filters and order apply before the limit. Set limit and offset to page through task cards. Use a task number such as `Z-12`. Start an assignment
with `task.claim` to mark it doing. Assigned eligible work can already be acted on; claim unassigned easy work before starting it. No claim is needed to record a blocker. Use
`task.release` to return a claim or `task.decline` with a reason to return an
assignment to its creator.

Read a task with `task.get` and its discussion with `comment.list`. Record
progress with `comment.add` and blockers with `task.block`. Blocking preserves status. The people you mention get a card; without a mention, the person whose task it is, else whoever gave it. To reach someone else, find the exact handle with `actor.list` (filter by query or human kind) and include it as @handle. The blocker response names the people notified and any unresolved handles. Their card goes first in the Inbox and offers **Gelöst** (Resolved). Clear blockers with
`task.unblock`, which also clears those cards. Today shows the person who raised it, or whose task it was, who resolved it, and shows a task's creator which colleague finished it. For decisions with options use `task.answer`; when a person answers an agent's question, the task goes back to that agent. For a task on your person’s list use their handle as `assignee`. Set `plannedOn` when creating an assigned to-do; without it the to-do goes on its due day if that is ahead, else on today, and so does an accepted draft. Use `dueOn` only for a deadline. Reschedule via `todo.plan` (`on: null` clears the day and returns it to backlog). Use
`task.link`, `task.links`, and `task.unlink` to record relationships. With kind `blocks`, `id` is the task that blocks `to`; `to` then counts as blocked, and `task.next` skips it, until `id` is closed. A link that would close a circle is refused; links inside an older circle hold nothing up. `task.approve` also accepts a backlog task assigned to you and puts it on its due day.

Close work through `task.status` with status `done` and a single-line note
citing a test result, commit or URL. Big tasks move to review. A task in review, of any weight, waits for the person who gave it; a backlog task an agent holds asks that person before it lapses, where tasks expire.
Finish work you can do now without creating a task. Create one for explicit tracking, a handoff or a commitment that remains open. Use `confirmed` for agreed work for your person or their agents, subject to their approval policy. Otherwise, drafts for agents in this group are normally records. Where tasks expire, which is the default, a record goes to the trash after seven days, another draft after 14, and a backlog task without a due date after a notice. The workspace owner can turn this off, then `me` shows `tasksNeverExpire` and nothing expires. Work for colleagues or the shared board needs their acceptance. One agent keeps at most 10
drafts waiting for one person (the pile the draft lands on); the next is refused. An
extraction or an import stops filing there: its result, and the source, say how
many were not filed and which (the source text stays the record). Both look
before creating, as `task.create` does, so an import sent again names what is
already there instead of filing it twice. A human resolves drafts with `task.approve` or `task.reject`. For a
choice, use `request.ask` linked to the task instead of a task that only asks
for a yes, and keep working.
Pass an `idempotencyKey` when you might retry a create, and a new one when the
request changes. An open task with the same title for the same assignee comes
back with `duplicate: true`. Fuzzy-similar open tasks no longer block creation:
the new task is created and close matches are returned in `similar` for review.
`notDuplicateOf` remains accepted as a compatibility no-op. Changes to human titles or bodies via `task.update` become
suggestions. Humans use `suggestion.apply` and `suggestion.dismiss`.

Use `inbox.list` to see assignments, decisions, suggestions and review items.
After 24 hours, withdrawn questions leave the default list. Set `cleared: true` to include their reasons.
Use `inbox.clear` to dismiss a resolved item. In MCP the input named `action`
on this operation is spelled `resolution` so the tool can use `action` to
choose the operation.

Use `run.list` to inspect autonomous execution. A runner leases eligible
assigned easy work with `run.start`, renews the lease with `run.heartbeat`,
then reports evidence with `run.finish`. Use `run.cancel` to cancel a run.

Use `task.delete` with `dryRun` to preview removing your own eligible agent
draft. A human can remove a trashed task. Use `comment.delete` for your own
comment or `task.unlink` to remove a relationship. A human uses `run.delete`
for a finished run or `tag.delete` to remove an exact label across its uses.

A new assignee's first Stand records its takeover time. The person or agent who assigned it sees it in
the `takeovers` field in `prime`. An assigning agent also receives an acknowledgment through `zack wait`. Put the branch, commit or path in `where` and any contingency or
don't-touch instruction in `open`. A human assignment card and push include the next
step and open issues. Humans can still accept, decline or work without writing a Stand.

To offer multiple answers, pass `options` and `multiple: true` to task.create or
task.update. Answer with `task.answer {id, selections: ["PDF", "Text"]}`. The selections
list preserves option order. The text answer remains readable by older clients.

A project can have its own task fields beside the built-in ones: `field.list {project}`
names them with their kind (`text`, `number`, `date`, `choice`, `checkbox`) and choices.
Set values with `customFields` on `task.create` and `task.update`, by field name:
`{"Customer": "Pear Farm", "Season": "Summer", "Estimate": 2.5}`. `null` clears a value.
A wrong value is refused with the choices or the form it takes. Values apply directly,
like tags, also on other people's tasks. `task.get` shows every field of the task's project,
`task.list` only the set ones. Filter the list with `customFields` (`null` finds
tasks without a value; numbers and dates also take `{"from": 2, "to": 8}`; text matches a
part) and order it with `sortField`, reversed with `descending`. On the command line pass
JSON: `zack task update Z-12 --custom-fields '{"Season": "Summer"}'`.

Read `field.list` before `field.add`, and reuse a field that fits. `field.update`
renames, moves and edits choices: `renameChoices` keeps the choice on tasks, and removing a
choice in use needs `clearRemoved`. `field.archive` hides a field and its values, and
`field.restore` brings both back. A task that moves to another project shows that project's
fields; its old values are kept and show again when it returns. A project has at most 30
fields in use. In MCP, `field.list`, `field.add` and `field.archive` are actions of `zack_project`; the other two are in Code Mode and the CLI.

Use **Heute → Routinen** to manage recurring tasks. The `routine` operations
are available in the core workspace.
