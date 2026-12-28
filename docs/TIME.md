# Time

Who worked on what, for how long. One key starts and stops a timer, a phrase adds what was forgotten, one view shows the week.

## Tables (0077)

| Table | Holds |
|---|---|
| `time_entries` | person_id (whose time), author_id (who noted it), agent (an agent's own work), session_id, issue_id, project_id, note, started_at, ended_at (null: runs), zone, day, timer, cut, billable, rate_cents, external_ref, print |
| `time_projects` | One row per project: billable, rate_cents, currency, budget_minutes |
| `time_locks` | from_day, until_day, person_id (null: everybody) |

`day` is the date on which the entry began in the zone it was written in. An entry counts for that day, for everybody who looks and in every export. Its length is the real time between start and end in whole minutes, counted so that entries that follow each other add up, so a day has 23 or 25 hours when the clocks change. Every amount is rounded per entry. A week starts on Monday.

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

The record of a person in the replica says `admin` for owners and admins, so the app knows whether it has everybody's time.

A lock and a change of role make every copy load again.

## Words

`zack_proto::phrase` reads and writes one phrase for the app and the command line, in English and German: `1:30 yesterday Z-12 call`, `9-11 #infra`, `since 9`, `90m`. A phrase without a time starts a timer. In a cell of the week a bare number is hours up to 24, then minutes. More hours in a cell become an entry after the last one of that day, fewer shorten what was entered by hand.

A timer over ten hours, or one that ran while the computer slept, asks once and proposes the end: when somebody was last at the app, or when the computer fell asleep.

## Command line

`zack time start [phrase]`, `stop`, `add <phrase>`, and `list` and `save` like every operation. The command line acts as the agent of this computer, so what it writes carries that name and is not billable until the person says so. `zack export` writes `time.csv`.

## Imports

- **Clockify.** The app reads the detailed report as CSV: Time, Export, Import from a CSV file. It says what is in it, who and which projects are missing, and writes only after a yes, in batches of 250. The same file again changes nothing. With an API key, `zack keys set clockify/API_KEY --host api.clockify.me --as header:X-Api-Key` stores it once, and `zack time clockify --key clockify/API_KEY` writes the same table for everybody in that workspace. The server makes the calls and adds the key, so this computer never has it. The table is not written by the command line directly into Zack, because an agent may not say which hours of a person are billable. Hours that came with the report and come again with the key stay one entry.
- **Version 1.** `zack migrate-v1-time --workspace <id> --zone <name>` turns `legacy_records` into entries, project settings and locks: approved weeks for their person, `locked_until` for everybody. Without `--apply` it only counts. An entry that came from Clockify keeps that name. Timers that nobody stopped, hours of agents, tags, cost rates and invoice numbers stay in the archive.

## Not here yet

Proposals from signals, handing in a week for approval, absences, a PDF of hours.
