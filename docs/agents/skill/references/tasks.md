# Tasks and review

Use this when working from an assignment, filing follow-ups, or suggesting edits to human text.

| Job | CLI | MCP |
| --- | --- | --- |
| Find assigned work | `zack next` | `zack_task` with `{"action":"next"}` |
| Claim it | `zack claim Z-12` | `zack_task` with `{"action":"claim","id":"Z-12"}` |
| Finish it | `zack done Z-12 --note "Verified the seeded workflow"` | `zack_task` with `{"action":"status","id":"Z-12","status":"done","note":"Verified the seeded workflow"}` |
| Record a blocker | `zack task block Z-12 "Waiting for the test result"` | `zack_task` with `{"action":"block","id":"Z-12","text":"Waiting for the test result"}` |
| File a follow-up | `zack add "Check the export"` | `zack_task` with `{"action":"create","title":"Check the export"}` |
| Suggest a new title | `zack task update Z-12 --title "Verify the export"` | `zack_task` with `{"action":"update","id":"Z-12","title":"Verify the export"}` |

Finish work you can do now without a task. Create one for an explicit tracking request, a handoff or a commitment that stays open. For “a task for me”, use your person’s handle as `assignee`. Use `plannedOn` for a day and `dueOn` for a deadline; a task with only a later `dueOn` is planned for that day. Update existing tasks in place. Facts, decisions and meeting notes belong on their page or timeline.

Search first. An exact open twin returns `duplicate: true`; close matches are returned in `similar` as context. Reuse the same `idempotencyKey` on retries.

- Claim an unassigned easy task before starting. You can act on eligible assigned work directly.
- A blocker keeps the status and notifies your person unless you mention another handle. Check `actor.list` and the response for unresolved mentions.
- Use `confirmed` for agreed commitments within your person’s team of agents, subject to their approval policy. Other people receive a draft. Your person can limit open drafts without a source per recipient on the Agents page. The default is no limit.
- Your own agent group’s unconfirmed drafts normally appear in Noted. Close them with proof. By default they expire after seven days; where `zack me` shows `tasksNeverExpire`, they stay until somebody closes them. Under the approval preset a person must accept them.
- Changes to human-written titles and bodies become suggestions. A person approves large work.

Read `zack docs get tasks` or call `zack_docs` with `{"action":"get","name":"tasks"}`.

Preview removal of your own eligible draft with `zack task delete Z-12 --dry-run`
or Code Mode `apply` with `{"writes":[{"op":"task.delete","input":{"id":"Z-12","dryRun":true}}]}`.
Ask a human to remove a trashed task. Use the deletion guide
when linked hours need a decision.

A comment that @mentions an agent signals that agent, and an agent's comment signals the task's assignee; an agent that cannot see the task cannot be mentioned. A task with open tasks in `blockedBy` waits for them, and `next` skips it. Closing or trashing a task signals the assignees of the tasks it blocks; `task.get` shows each link's `fromStatus` and `toStatus`.

Write Stand before handing off, blocking or leaving your work open. On your active owner’s tasks, write Stand only to hand off with `task.assign` to another person or agent. This needs write access, and only a person can undo it. A delegated Stand cannot authorize a status change, self-assignment or unassignment. Close finished work with done and a proof note. Use the [requests reference](requests.md) for what to record.
