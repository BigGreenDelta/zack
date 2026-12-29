# Time

Who worked on what, for how long. One key starts and stops a timer, a phrase adds what was forgotten, one view shows the week.

## Tables (0077)

| Table | Holds |
|---|---|
| `time_entries` | person_id (whose time), author_id (who noted it), agent (an agent's own work), session_id, issue_id, project_id, note, started_at, ended_at (null: runs), zone, day, timer, cut, late, billable, rate_cents, currency, external_ref, print, table_ref, table_print |
| `time_projects` | One row per project: billable, rate_cents, currency, budget_minutes |
| `time_locks` | from_day, until_day, person_id (null: everybody), state (`handed_in`, `settled`, `returned`), note |
| `time_imports` | What one import wrote and what was there before, by its event |

`day` is the date on which the entry began in the zone it was written in. An entry counts for that day, for everybody who looks and in every export. Its length is the real time between start and end in whole minutes, counted so that entries that follow each other add up, so a day has 23 or 25 hours when the clocks change. Every amount is rounded per entry. A week starts on Monday.

## Rules

1. **Rights.** A person sees and changes their own entries. Admins see everybody's and change nobody else's. To undo an import needs the right of today over every person in it, else it is refused as a whole. An agent with the private grant sees those of its person, any other agent only what it wrote for them.
2. **Hidden issues.** Whoever may not see the issue gets the entry without the issue and without the note. This holds for the list, sync, the history, receipts and every export. Who cannot read the issue cannot move the entry away from it either. When an entry changes its person, every copy loads again.
3. **Money.** Rate, budget and amounts leave the server for admins only. An entry gets the rate and the currency of its project when it is saved for the first time, when it moves to another project and when a person takes it from an agent. After that neither changes. Without a rate it has no price, and no later rate gives it one. A rate of 0 is a price, but the app shows no amount for it. Sums are per currency.
4. **One timer.** A person has at most one running entry, and a unique index says so. Timers of one person never overlap: each ends at the latest when the next one began. This holds for every way in, also for an edit by hand, and only the server says it. The app cuts what has not been sent yet, so that it looks the same offline. The order in which the starts arrive does not matter, so two devices that were offline agree in the end and lose nothing. An entry that ended this way says `cut`. To take back a switch takes back both halves, and what a save did to other entries is in its own events.
5. **Stop.** A save with nothing but `end` stops a timer whatever revision it was made for. To move an end by hand, name the start too. Of two stops the earlier one counts.
6. **Clocks.** The client says when it happened. A start or stop up to a minute ahead is taken as now, more than that is refused. A clock that was ahead while the app was offline shows in the queue once it is right again: then timers that wait there move back by the same amount, so how long something took stays. A single timer that still runs says nothing about how long, so the app asks when it began and sends it after the answer, however late that comes. A week that is handed in waits for the hours of its days. By hand, nothing after today.
7. **Agents.** While a session works on an issue the server notes it as `agent` time from the beats of that session. It is not billable and in no total of a person. It ends at once when the issue is given to somebody else, done, canceled or archived, and a session that goes on naming that issue starts nothing new. Only the person can take it as theirs. An agent can add an entry for its person and stop their timer. It says nothing about billing in either direction and changes no entry that is there, also not by a timer that would shorten a finished one. What it adds carries the agent as author.
8. **Closed days.** Nothing comes into a closed day and nothing leaves it: no start, stop, move, import or undo. A timer that ran when the day was closed may end, and the own work of an agent is still noted. These hours are `late` and stand beside every sum of people and of agents, never in it and in no budget, until an admin opens the days and closes them again.
9. **Weeks.** A person hands in their own week, from Monday to Sunday, and its days close at once, so an admin decides about exactly what was handed in. As long as it waits the person may take it back. An admin settles it, or returns it with a reason, and then it is open again. Every new try has an id of its own, so nobody settles a week that changed since they looked. A week in which a timer runs cannot be handed in. `locked` on an entry says that it cannot change, `settled` that an admin agreed. No agent does any of this.
10. **People who leave.** Removing a person ends their timer and those of their agents in the same step. A new role loads every copy again.
11. **Overlaps** by hand are kept and shown. Nothing is thrown away.

## Operations

`time.list` (read): `person?, team?, project?, issue?, company?, from?, to?, running?, agent?, limit?, cursor?`. Own time unless `team` or `person` is named. Answers with entries, `total_count` and `sums` per person and project over the whole filter.

`time.save` (write), one of:

- `entry`: `id, expected`, then only what changes: `issue, project, start, end, note, billable, agent, zone, archived`. A new one without `end` is a timer. `end: null` lets it run again.
- `project`: `id, expected, billable, rate_cents, currency, budget_minutes`. Admins.
- `lock`: `id, person?, from?, until, state?, note?, archived?`. Admins, and a person for their own week.
- `import`: up to 250 rows with an `external_ref`. The same row twice changes nothing, a changed one is updated, `dry_run` does the same work and takes it back, so it counts exactly what would happen. With `clock` the times are what a clock in that zone showed. Admins for everybody, a person for themselves. To undo the event of an import removes what it brought and restores what it changed, if nobody touched it since.

## What the app syncs

Three kinds: `time_entry` (own entries, for admins everybody's), `time_project` (rate and budget for admins only) and `time_lock` (own weeks and what is closed for everybody, for admins all). Week, team week, spent time, budget warning and CSV are computed from the local copy, so they work offline. A start or stop without network waits in the queue with the time it happened.

The record of a person in the replica says `admin` for owners and admins, so the app knows whether it has everybody's time.

A change of role and a lock for everybody make every copy load again. A week sends only its own entries.

## Words

`zack_proto::phrase` reads and writes one phrase for the app and the command line, in English and German: `1:30 yesterday Z-12 call`, `9-11 #infra`, `since 9`, `90m`. A phrase without a time starts a timer. In a cell of the week a bare number is hours up to 24, then minutes. More hours in a cell become an entry after the last one of that day, fewer shorten what was entered by hand. More hours than the day has are refused.

A timer over ten hours, or one that ran while the computer slept, asks once and proposes the end: when somebody was last at the app, or when the computer fell asleep.

## Command line

`zack time start [phrase]`, `stop`, `add <phrase>`, and `list` and `save` like every operation. The command line acts as the agent of this computer, so what it writes carries that name and is not billable until the person says so. `zack export` writes `time.csv`, line for line the table that the app exports: times as the clock showed them where the person was, with the offset of each moment, who entered it, whether it is settled, and minutes up to now for what runs.

## Imports

- **Clockify.** The app reads the detailed report as CSV: Time, Export, Import a CSV file. For every person in it, told apart by the address, somebody says who that is or leaves them out. If the file does not say whether the day or the month comes first, or in which time zone the clock hung, the app asks once and shows the first line as it reads it. In the hour that comes twice when the clocks go back, the duration in the report says which one is meant. Without a duration, or if both hours fit it, such a row is left out and counted, unless the entry with its ID is there already. Then the server counts what is new, changed, there already, closed and unclear, and only a yes writes it, as one step. The same file again changes nothing, whichever computer reads it. With an API key, `zack keys set clockify/API_KEY --host api.clockify.me --as header:X-Api-Key` stores it once, and `zack time clockify --key clockify/API_KEY` writes the same table for everybody in that workspace. The server makes the calls and adds the key, so this computer never has it. The table is not written by the command line directly into Zack, because an agent may not say which hours of a person are billable. Hours that came with the report and come again with the key stay one entry with both names. A report has no IDs, so an entry whose times changed in Clockify comes as a new one from there.
- **Version 1.** `zack migrate-v1-time --workspace <id> --zone <name>` turns `legacy_records` into entries, project settings and locks: approved weeks for their person, submitted ones as handed in, `locked_until` for everybody. Without `--apply` it only counts. An entry that came from Clockify keeps that name. Its entries carry `old`, and the app does not ask to hand in a week that has nothing else. Timers that nobody stopped, hours of agents, tags, cost rates and invoice numbers stay in the archive.

## Not here yet

Proposals from signals, absences, a PDF of hours.
