# Time

Who worked on what, for how long. One key starts and stops a timer, a phrase adds what was forgotten, one view shows the week.

## Tables (0077)

| Table | Holds |
|---|---|
| `time_entries` | person_id (whose time), author_id (who noted it), agent (an agent's own work), session_id, issue_id, project_id, note, started_at, ended_at (null: runs), zone, day, timer, cut, billable, rate_cents, external_ref, print |
| `time_projects` | One row per project: billable, rate_cents, currency, budget_minutes |
| `time_locks` | from_day, until_day, person_id (null: everybody) |

`day` is the date on which the entry began in the zone it was written in. An entry counts for that day, for everybody who looks and in every export. Its length is the real time between start and end, so a day has 23 or 25 hours when the clocks change. A week starts on Monday.

## Rules

1. **Rights.** A person sees and changes their own entries. Admins see everybody's and change nobody else's. An agent with the private grant sees those of its person, any other agent only what it wrote for them.
2. **Hidden issues.** Whoever may not see the issue gets the entry without the issue and without the note. This holds for the list, sync, the history, receipts and every export.
3. **Money.** Rate, budget and amounts leave the server for admins only. The rate is copied to the entry when it is written, so a new rate does not change old hours.
4. **One timer.** A person has at most one running entry, and a unique index says so. Timers of one person never overlap: each ends at the latest when the next one began. The order in which the starts arrive does not matter, so two devices that were offline agree in the end and lose nothing. An entry that ended this way says `cut`.
5. **Stop.** A save with nothing but `end` stops a timer whatever revision it was made for. To move an end by hand, name the start too. Of two stops the earlier one counts.
6. **Clocks.** The client says when it happened. A start or stop in the future is taken as now. By hand, nothing after today.
7. **Agents.** While a session works on an issue the server notes it as `agent` time from the beats of that session. It is not billable and in no total of a person. Only the person can take it as theirs. What an agent writes for its person carries the agent as author and is never billable until the person says so.
8. **Locks.** A finished entry in a locked period cannot be changed, moved, removed, undone or added. A timer that was started before the lock still arrives and can be stopped. Only admins set and lift a lock.
9. **Overlaps** by hand are kept and shown. Nothing is thrown away.

## Operations

`time.list` (read): `person?, team?, project?, issue?, company?, from?, to?, running?, agent?, limit?, cursor?`. Own time unless `team` or `person` is named. Answers with entries, `total_count` and `sums` per person and project over the whole filter.

`time.save` (write), one of:

- `entry`: `id, expected`, then only what changes: `issue, project, start, end, note, billable, agent, zone, archived`. A new one without `end` is a timer. `end: null` lets it run again.
- `project`: `id, expected, billable, rate_cents, currency, budget_minutes`. Admins.
- `lock`: `id, person?, from?, until, archived`. Admins.
- `import`: up to 250 rows with an `external_ref`. The same row twice changes nothing, a changed one is updated, `dry_run` only counts. Admins for everybody, a person for themselves.

## What the app syncs

Two kinds: `time_entry` (own entries, for admins everybody's) and `time_project` (rate and budget for admins only). Week, team week, spent time, budget warning and CSV are computed from the local copy, so they work offline. A start or stop without network waits in the queue with the time it happened.

A lock and a change of role make every copy load again.

## Imports

- Clockify: `zack time import clockify` reads with a key from the vault, or a CSV export of Clockify. Batches of 250, repeatable.
- Version 1: `zack migrate-v1-time` turns `legacy_records` into entries, project settings and locks. It counts first and writes with `--apply`.

## Not here yet

Proposals from signals, handing in a week for approval, absences, a PDF of hours.
