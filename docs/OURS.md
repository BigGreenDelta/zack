# Working on this fork

This is a fork of [Zack](https://github.com/duozokker/zack). The author releases often, and every release is merged into our `main`. Each line we change in one of the author's files can conflict in that merge, so keep our changes small. For setup and code structure, read [CONTRIBUTING.md](../CONTRIBUTING.md) first.

## Keep changes small

- Put our code in new files. Call it from the author's file with a few lines at one clear place.
- Do not reformat, rename or tidy the author's code. A general fix is better sent to the author.
- Do not edit the author's workflows. Ours start with `ours-` in `.github/workflows`.
- The fork is public. Use invented names and data in code, tests and commits.

## Task pages

Click the task key in the panel or choose `Open full page` in its menu. Use `Shift+F` to switch between the page and the panel. Browser Back returns to the original view. The key is a link, so the browser can also open it in another tab or copy its address.

Both `/tasks/Z-12` and `/t/z-12` open a page. The prefix is required. `/tasks` opens the list and `/?t=12` still opens the panel. Extend `taskNumber` in `apps/web/src/tasks/task-link.ts` for new project prefixes. The page renders the same `PanelBody` as the drawer. `TaskSections` places the fields, handover and history on the right when there is room.

## Proposed tasks, ideas and wiki pages

People see `Proposed` for work awaiting approval. Use `labels.statusDraft` for that state and `webTasks.draftBy` for its author. Unpublished text and unstarted experiments still use `Draft`.

Keep `draft` in storage, operations and agent instructions. The task filter and CLI status flags accept both names and send `draft`. The web and desktop command palettes also match both names.

On the Agents page, the signed-in agent owner or workspace owner can limit open drafts without a source per recipient (1 to 1000, blank for no limit).

New wiki pages by a person's agents are drafts too, unless that person chose "Published at once" on the Agents page. The rules and the undo are in `packages/core/src/ops/agent-pages.ts`; the choice is `newPages` in the person's `capability_profile`, so it needs no table of ours.

## Database changes

Never add files to `packages/core/src/db/migrations`: that numbering is the author's.

| What           | Where                                                 |
| -------------- | ----------------------------------------------------- |
| Our tables     | `packages/core/src/db/schema-ours.ts`                 |
| Our migrations | `packages/core/src/db/migrations-ours`                |
| Our journal    | `drizzle.__drizzle_migrations_ours` in the database   |

1. Declare the table in `schema-ours.ts`, with a name that starts with `ours_`. It may reference a table imported from `schema.ts`, but must not export one.
2. Run `bun run db:generate:ours --name=<what>`. For hand-written SQL, add `--custom`.
3. Commit the SQL file and the `meta` folder.

At startup the author's migrations run first and ours right after, under the same lock. A new database gets all of the author's migrations before our first one; an existing one gets them interleaved over time. Write ours so that both orders work: add our own tables, and avoid altering the author's. The production build copies both folders. If you set `ZACK_MIGRATIONS_DIR`, our folder must sit beside it, with `-ours` added to its name.

## Project task keys

A task has one permanent number (`num`) and a display key (`key`). Keep the number for links such as `?t=294`, integrations and stored references. Show the key when available. A task without a visible prefix uses `Z-294`. The number, `Z-294`, the current key and previous keys all work in task reference fields, in either case.

- Call `project.prefix` with `name` for a free suggestion. For example, "Home and life" gives `HOME` if it is free. With an existing project's `slug` and a proposed `prefix`, it reports `available` and `changes`, the count of visible tasks that would change keys. A preview reserves nothing.
- Set `prefix` on `project.create` or `project.update` with the usual settings rights. Use 2 to 10 ASCII letters and digits starting with a letter. Storage is uppercase. Omit it to leave a setting alone. Pass `null` to remove one. The project returns its own `prefix` and the nearest visible `effectivePrefix`.
- Each prefix owner has a separate counter. A subproject without a setting follows its nearest ancestor with one. First assignment numbers existing tasks by creation time, breaking ties by `num`. Renaming a prefix keeps the numbers. Moving back to a project recovers its original number. All spellings claimed by a project stay reserved to it, including after a deletion or undo.
- Migration `0020_task_prefix.sql` puts settings in `ours_project_prefix`. Its triggers allocate numbers under the same transaction lock as other writes. The permanent reservations in `ours_prefix_claim` and `ours_task_number` survive deletes so that history can restore the original keys. Never recycle them.
- Before moving tasks or projects with manual SQL, run `SELECT pg_advisory_xact_lock(60217002)` in the same transaction to take locks in the same order as Zack.
- Use `keyOf(db, task)` or `keyOf(db, tasks)` in `packages/core/src/task-keys.ts` under the reader's rights. Hidden or missing tasks return `undefined`. For operations use `taskRef` and `getTask` from `ops/fields.ts`. Register new nested task results in `ops/task-replies.ts`. The operation wrapper adds keys in one query and keeps them out of the stored task snapshots.

## Hidden projects

PostgreSQL itself hides projects from people and agents who may not see them. A new project is hidden: only the workspace owner sees it until a group gets a level in it, or Everyone does. The answer to creating a project says who sees it. The workspace owner sets up groups in the browser: Settings, Groups, or the button "Groups" on the Projects page.

| May do in the project | View | Edit | Admin |
| --- | --- | --- | --- |
| Read tasks and pages, suggest changes | yes | yes | yes |
| Create and change tasks and pages, set values of fields, set the project's status | no | yes | yes |
| Rename the project, change its settings and its place | no | no | yes |
| Add, change and archive custom fields or group by a choice field | no | no | yes |
| Archive, restore and delete the project, create subprojects | no | no | yes |
| Choose which groups have it, with which level | no | no | yes |

| What                        | Where                                                                    |
| --------------------------- | ------------------------------------------------------------------------ |
| Who may see what            | `ours_group`, `ours_group_member`, `ours_group_project`, `ours_agent_set`, `ours_agent_project` |
| The rules                   | `packages/core/src/acl/install.ts`, rebuilt at every start, after both migration folders |
| The caller of one operation | `packages/core/src/acl/identity.ts`, called in `ops/index.ts`             |
| Which level an operation needs | the lists in `packages/core/src/acl/needs.ts`; the words of a refusal in `acl/words.ts` |
| Who has which level         | `acl.levels` in `install.ts`, read through `packages/core/src/acl/levels.ts` |
| Changing groups and levels  | `packages/core/src/ops/groups.ts`, for a person, never through an agent  |
| After every write           | `packages/core/src/acl/rights.ts`, called in `ops/index.ts`: who gained or lost a project |
| An agent's projects         | `packages/core/src/ops/agent-projects.ts`: chosen on the connect screen or the Agents page |
| What such an agent may write | the list in `packages/core/src/acl/agents.ts`                            |
| The screen                  | `apps/web/src/groups`: in the settings window and as the page `/groups`, and the line "Visible to" on a project's page |
| What someone sees, and why  | `access.sees` for one person or agent, `access.explain` for one project   |
| What the server sends or reads on its own | `packages/core/src/acl/recipients.ts`: pushes, Slack, chat, digests, what a model is shown |
| A limited token for a bot   | `packages/core/src/acl/tokens.ts`, `apps/web/src/agents/BotToken.tsx`     |
| Tests                       | `packages/core/test/hidden-projects`: every operation, called by people who may not see a project |

- Everyone is a built-in group: all active people are in it. It cannot be renamed, deleted or given members, and its level is None, View or Edit, never Admin. It is a row of `ours_group` with a fixed id (`everyoneId` in `schema-ours.ts`) and no rows in `ours_group_member`. The names Everyone and Alle are taken.
- A person has the highest level of Everyone and of their groups. The workspace owner has Admin everywhere.
- A project follows its parent until it has a setting of its own. The first one replaces all of the parent's, so set every group that should keep it: `group.project` names the other groups that had a level and have none now (`lostAccess`).
- None is a setting too. In a subproject where no group has a level it is kept as "Everyone: None", so the project stays closed. Only the level "parent" makes it follow again: it takes off the level of the group it is set for, and the project follows once no group has a level left. The answer says "parent" only when it does. Deleting the only group of a subproject closes that project the same way, and `group.delete` names it (`closed`). A project with no setting up to the top is hidden.
- An agent has Edit at most. Only an agent of the workspace owner without projects of its own can do what the owner can, except what is for people only: levels and groups.
- Only the workspace owner in person creates, renames and deletes groups, chooses their members and raises Everyone from None. An Admin gives existing groups a level, and may lower Everyone. An Admin cannot leave a project without a group that has Admin and somebody in it; only the owner can.
- While the workspace has one person, the screens show one sentence about that and no "hidden" line for each project (`isAlone` in `apps/web/src/groups/model.ts`). An Admin is not offered to raise Everyone from None.
- A project is created by the workspace owner, a subproject also by an Admin of its parent.
- Everything without a project (loose tasks, clients, playbooks, meetings) has no level and is open to all, as before.
- A refusal says which level is missing, and who can give it. It says nothing about a project the caller cannot see: that answers as if it did not exist.
- A new write of the author's must go on a list in `acl/needs.ts`. `needs.test.ts` fails until it is there, and names it. The database decides whatever the list says; the list refuses early and with the project's name. `levels-*.test.ts` calls every operation at each level and compares both.
- What a level protects, the database checks per row: any column of `project` except those of the status and the last activity needs Admin (`lively` in `install.ts`), and so does every row of a table in `settings`. A new column of the author's on `project` needs Admin until it is added there. Undo follows the same check.
- A person who only views can suggest a change to a page, like an agent. Suggestions and reports go to the page's owner if that person may edit it, else to the workspace owner. An open question stays in the inbox of someone who lost Edit; they can clear the card, not answer it.
- A write that would make a closed project, or anything in it, visible to everyone is refused and names the projects. This holds for every operation, an undo too: the database notes each row that leaves the closed projects (`opening` in `install.ts`). A row that names a project by its address is looked at once more at the end, because undoing a new address changes the rows before the project. The workspace owner repeats the call with `openToEveryone: true`, which every write accepts; the browser asks first. Nobody else can.
- "Closed" means that Everyone has None. So a member cannot move a task or page out of such a project to a place without one, or to a project that Everyone sees. Between projects they can edit, and from an open to a closed one, they can.
- A page takes its subpages to another project (`ops/doc-tree.ts`): one statement for all of them, the same levels as for one page, and one history entry in which a subpage has nothing but its project. The undo is the same step the other way. It stops when a subpage has gone elsewhere since, and takes along what was made below the page meanwhile. `bringSubpages` is called in `doc.move`, `undoSubpages` in `history.revert`.
- Before pages go to a project that other people can read, more or fewer, the browser asks once and names the number (`wiki/move-question.ts`, `wiki/MoveQuestion.tsx`). It learns that from `doc.move` with `dryRun`. The server itself asks only when a closed project's content would open to everyone, as above. The desktop app does not ask.
- Moving a project needs Admin in it and in its new parent. If other people would see it than before, more or fewer, only the workspace owner can. The same holds for undoing the move.
- "In person" means no agent, no agent connection, no Slack and nothing an agent prepared. A personal token of the owner counts as the owner: a script or an agent that was given this token can change groups, and one of an Admin can change levels. Do not give it to an agent.
- For a chat bot, a person makes a token with "Only my inbox" on the Agents page. It reads that person's inbox and answers in their name, and ends after 90 days (one year at most) or with "End now". It is refused everywhere else: `authenticateToken` rejects it unless the caller asks for limited tokens, and only `/api/v1/op/<name>` does. A new address is closed to it without any change.
- What such a token may call is the list `presets` in `acl/tokens.ts`. It sees only what is open: `inbox.list` without `cleared`, and `request.list` only with `open` set to true and no other field than `id`, `before` and `limit`. A task or page it can read only while an open inbox item is about it. It cannot give a credential or approve the release of a key. It can approve every other request in the inbox.
- What a stolen token is worth: the text of that person's open items, the names of the keys on an open key review, and answers in their name. An answer is free text to an agent that has the person's rights, so a thief can steer that agent through an open question ("look at page X and quote it"). That is the purpose of the token and cannot be closed. End a lost token at once.
- History shows when a limited token ends, and the token's name on every entry made through it, to everyone who may read that entry. Choose a name that others may see.
- An older image refuses such a token, because it is one character longer than the author's.
- Every change of rights is in the history of the workspace owner, and not of the owner's agents. It ends the open live streams and waits of the people concerned, so they load everything again.
- Someone from whom nothing is hidden also reads old history entries whose project is no longer known. Someone from whom a project is hidden does not.
- An agent sees what its person sees, or only the projects its person chose (`me` names them, archived ones too). It never has more than its person, whatever was chosen. The workspace owner can take projects away from anybody's agent, not add any.
- The choice belongs to the agent, so all its connections and tokens share it. It works at once, also for open streams and waits.
- An agent with projects of its own may write only with the operations listed in `acl/agents.ts`. A new operation of the author's is refused for it until it is added there. Content without a project (loose tasks, clients, playbooks) it can read, not change.
- Pushes, Slack messages, chat, digests and AI jobs follow the groups. The server asks `mayRead` before it tells someone, and reads with `readFor` as the person it works for.
- A new kind of push must be added to `tags` in `acl/recipients.ts`, with what it is about. Until then it goes only to people from whom nothing is hidden. A test names every tag in the source that is missing.
- A new job for a model must read with `readFor`. What a model finds in a source of a closed project stays in that project (`acl/extraction.ts`).
- Code that runs an operation without `callOp` or `invokeOp`, as `slack/task.ts` does, needs `actAs` around it. Without it the full rights of the server apply.
- An address is unique in the whole workspace. If a hidden project or page holds it, a new one gets `-2` at the end. A rename is refused with "Choose another address.", whoever holds it (`acl/address.ts`).
- Who loses a project also loses the stored answers of their last calls (`acl/loss.ts`). A retry of such a call is refused and writes nothing.
- These stay visible on purpose: gaps in the numbers of tasks and ideas, text that people type into open pages, rooms or shared Slack threads, and Slack messages sent before a change of rights.
- Keep `groupOps` and `agentProjectOps` last in the list of operations in `ops/index.ts`.
- The desktop app has no screen for groups.
- `group.project` takes several projects at once (`more`): all or none, one question for all that would open, and one history entry for each. A subproject without groups of its own gets none when its parent is in the same call: it would stop following, and the parent's other groups would lose it.
- With `keepOthers` a subproject that gets its first group takes over what the parent's other groups had there. The browser always sends it. Without it the first group replaces them all, as before.
- `everyGroup` with the level `parent` takes every group's setting off a subproject, so it follows its parent again. The browser's "Same as <parent>" always sends it.
- The browser shows nobody a button that the server would refuse. Ask `useRights()` in `apps/web/src/groups/rights.ts` (`owner`, `mayEdit`, `mayAdmin`, `mayShare`) before showing a new one; for a key, `useViewOnly()` says why nothing happens. Which level an operation needs is in `acl/needs.ts`.
- Somebody with View reads a task in `tasks/ViewTask.tsx`, without fields. What they type into a page is not saved: the bar in `wiki/SuggestChange.tsx` sends it as one suggestion or discards it.
- A project's Admin reaches "Who has access" and the levels of that project from its page (`groups/ShareProject.tsx`), never the page `/groups`, which is the owner's. After a project is made, `groups/MadeProject.tsx` says who sees it.
- The levels are one list, `levels` in `apps/web/src/groups/model.ts`, and every sentence that explains the rules is in `ruleText` beside it. Change both there when the rules change.
- The rules follow foreign keys. A new table is covered at the next start if it has a primary key of one column and a key of one column to a project, task, page or another covered table. A reference kept as text is not covered: add it in `install.ts`, as the page of an inbox card is (`card`).
- A custom field's value belongs to its task and to its field, and shows only to those who see both projects: a task keeps the values of a project it has left. A step that would delete or orphan a value its caller cannot see (deleting the task, removing a choice, undoing either) is refused (`acl/fields.ts`).
- A card about a page is seen only by those who may read the page. If the page's owner may not, suggestions and reports go to the workspace owner (`pageRecipient` in `ops/page-notices.ts`).
- Reading a page is enough to suggest a change or to report it, also for an agent that may only view. Custom fields themselves are not for agents with projects of their own; they may set values.
- A name inside a JSON column has no key either. Rows that name a record there (a meeting's proposals, suggestions for the portfolio, the card about someone switched off) are hidden with it, and so is their history: `naming` in `install.ts`. A model's suggestions on a source and ids kept in JSON are taken out of each answer (`conceal` in `acl/identity.ts`). `stored-json.test.ts` fails for a new JSON column until it has a decision.
- A history entry that holds a suggestion or a meeting's proposal naming a project or record that is gone is read only by those from whom nothing is hidden, like the row itself, also when the entry is mostly about something else (`acl.names_gone` in `install.ts`). An entry that itself deletes or renames what is named stays with those who could see that. Older entries got the mark in `0008_history_gone.sql`.
- A meeting is compared only with the tasks its owner may see. Deleting or skipping a meeting of a closed project also deletes the portfolio suggestions made from it.
- Two tables that refer to each other stop the start with "circular keys". Add one of the two keys to `pointers` in `install.ts`.
- A deletion is refused when it would open something: a row that outlives its closed project or asset would belong to nothing, so everyone could read it. The refusal names what to move first (`packages/core/src/acl/deletions.ts`). Which rows, the foreign keys say: a new table is covered too. Tables whose rows may stay behind are listed as `personal` and `derived` in `install.ts`.
- A win can hang on two things, such as a project and a contact. A deletion after which somebody new could read it is refused in the same way and names the win, for the workspace owner too.
- What the caller cannot see neither stops a deletion or an undone creation nor is told of. It lets go of the deleted record, or is removed where somebody new could read it. That is an entry of its own in the history, which the workspace owner can undo after the deletion itself is undone. Which keys: `naming` in `acl/unseen.ts`. Only who sees every project reads that entry, and the undo of it. A project moved to a target takes unseen tasks and timeline entries along. A key that is not listed there still gives "Other records depend on this change."; so does an unseen task or routine that would open. The preview says it too.
- A preview (`dryRun`) of a deletion tries it and takes it back (`keepClosed` in `acl/deletions.ts`), so it refuses with the same words when a level is missing, when only the workspace owner may do it, or when something would open. An agent's preview does not need the approval that the deletion needs.
- An answer never carries the id of a hidden record another one points at: the columns in `pointers` come back as null.
- The rules add two columns to the author's `event` table, `acl_refs` and `acl_projects`.
- The database login must be a superuser, as in the usual container. Otherwise the start stops and prints the statements a superuser has to run once. They count for one database, not for the whole server: after a restore into a new database, run them there again.
- `ZACK_ACL=off` starts without the rules, as an emergency exit: no levels, everybody may do everything. It refuses to start while a project is hidden from anybody, or an agent has projects of its own. With None as the default this means: raise Everyone in each project first, unless the workspace owner is alone.
- When the rules cannot be built, the server does not start and says "Access rules failed at", and `ZACK_ACL=off` alone refuses because something is hidden. Then stop the server, make a backup and run this line with `psql` as the database's owner. It keeps all levels in the schema `saved` and gives everybody Edit in every project; `ZACK_ACL=off` starts after it, and everybody can see everything until you go back:

  ```sql
  begin; create schema saved; create table saved.levels as table ours_group_project; create table saved.agents as table ours_agent_set; create table saved.agent_projects as table ours_agent_project; create table saved.projects as select id, parent_id from project; delete from ours_agent_set; insert into ours_group_project select '00000000-0000-4000-8000-000000000005', id, 'edit' from project on conflict (group_id, project_id) do update set level = 'edit'; commit;
  ```

  With an image that can build the rules, stop the server, run the line below, remove `ZACK_ACL=off` and start. Projects made in between are hidden then, or follow their parent. A project deleted in between stays as closed as it was, for its history, and a subproject whose only group is gone gets None for Everyone:

  ```sql
  begin; delete from ours_group_project; insert into ours_group_project select l.* from saved.levels l join ours_group g on g.id = l.group_id; insert into ours_deleted_project select * from saved.projects s where not exists (select 1 from project p where p.id = s.id) on conflict (id) do nothing; insert into ours_group_project select distinct '00000000-0000-4000-8000-000000000005'::uuid, l.project_id, 'none' from saved.levels l left join project p on p.id = l.project_id left join ours_deleted_project d on d.id = l.project_id and p.id is null where coalesce(p.parent_id, d.parent_id) is not null and not exists (select 1 from ours_group_project r where r.project_id = l.project_id); delete from ours_agent_set; insert into ours_agent_set select s.* from saved.agents s join actor a on a.id = s.agent_id; insert into ours_agent_project select p.* from saved.agent_projects p join ours_agent_set s on s.agent_id = p.agent_id; drop schema saved cascade; commit;
  ```
- Careful with an older image on the same database. One from before the rules shows every project to everyone. One with the rules but without levels takes a project without any setting as open to everyone, and Admin as View. To go back, restore the backup from before the update.
- The migration to levels (`0007_everyone.sql`) hides every project that had no group from all but the workspace owner. Projects with a group stay as they were. Nothing becomes visible to more people. An existing group with the name Everyone or Alle gets the first characters of its id at the end of its name. A backup from before it goes the same way when it is restored.
- The author's own tests expect that everybody may do everything: `db/testing.ts` replaces `acl.standard()` for them in one place. Tests of the rules take that back with `hideProjects`. The demo data shares its projects in `scripts/share-demo.ts`.
- A start with nothing to migrate replaces the rules in one step, so another server on the same database keeps working. A start that migrates takes them off first: stop the other server before it.
- Before you restore a dump on a new server, run `create role zack_member nologin;`.

## Project sections

An Admin can open **Edit** in a project's menu and choose **Group the project by**. Pick a choice field or choose **New field** to start with Epic and a comma-separated list of names. The menu of each choice field under **Custom fields** also turns grouping on or off. **Nothing** returns to the ordinary list. Products with Sales tasks keep their two columns when ungrouped, including when a filter hides those tasks. Grouping never overwrites a task's side.

- Sections follow the order in the field editor. Select the heading to fold it for your account in this browser. **Add task** opens the composer with that section selected.
- Filters and sort order apply to the rows. Progress always counts all visible tasks in the section, including completed work and excluding trash (cancelled or rejected tasks).
- Subprojects participate through a choice field of the same name. Missing or incompatible fields go under **No Epic** (or the name of the field). Values outside the parent's list keep their sections after the current choices while work remains. Unassigned tasks come last.
- With Edit, drag one task or a selection to another section. Shift + Left and Shift + Right move between compatible sections. **Move to another section** is in the actions menu, also on phones. Undo with Z or the toast. A task stays in its own project.
- The signed-in app sets the field with `field.group` (Admin, `ours_project_grouping`, migration `0014`). The field ID survives a rename. Archiving the field suspends grouping until the field is restored or another is chosen. Agents still use `task.update` with `customFields`.
- `ops/project-layouts.ts` supplies the signed-in app's layout and totals with `project.list`. `projects/GroupedTasks.tsx` uses the shared task list and drag layer. The native client does not manage custom fields yet.

## Who is editing a wiki page or task description

The avatar beside a block means that person has the cursor there. A ring means typing. A small stop sign protects the block from local edits until the writer moves, leaves or pauses for four seconds. A list counts as one block. Two people who start together can keep typing. Saves and incoming changes always go through.

- `apps/web/src/editing/EditingPeers.tsx` takes the editor, text kind, record id and a reference to the saved Markdown and its version. In panel editors, avatars and locks take the place of the drag handle on that block so the text stays put.
- `editing/blocks.ts` matches a top-level position in that version. A confirmed lock can follow the same block for up to two seconds while the next version arrives. Without a match the avatar moves to the top and nothing locks. A reader's own changed block stays editable.
- `GET /api/v1/editing` streams the other people on this text. `POST` announces focus, typing or departure. The server holds tabs in memory and expires a silent cursor after 30 seconds. Draft text never travels this way.
- `server/editing.server.ts` accepts browser sessions only and checks row access again before sending. Only editors share avatars and locks. They follow the shared draft when one exists and the published text otherwise. Page readers can still suggest changes privately.

## All pages in the wiki

`doc.list` ends at 500 pages, so the tree, the move dialog and the archive read `doc.tree` instead: every page, without text.

| What | Where |
| --- | --- |
| The operation | `packages/core/src/ops/all-pages.ts`, not among the agents' tools |
| The lists in the browser | `docsQuery`, `archiveQuery` and `restingQuery` in `apps/web/src/wiki/all-pages.ts` |
| Drawing only the rows in view | `apps/web/src/wiki/RowWindow.tsx`, from 81 rows on |
| The sentence where a list ends early | `apps/web/src/wiki/EndsEarly.tsx` |

- The browser names the list it has (`known`), and the server sends only the pages that differ. It keeps the last 60 lists as digests in memory; after a restart the whole list is sent once.
- While changes keep coming in, a browser asks at most once a second. After one's own change it asks at once: use `refreshPages`.
- The keys of these lists start with that of `doc.list`, so the author's `invalidateQueries` for it reaches them too.
- Change the shown list only through `patchPages`. It keeps the server's list beside it, because the next answer builds on that one.
- An opened page's row is scrolled into view by `apps/web/src/wiki/show-current.ts`, once per opened page. The router puts the tree back to its old place after a page change, so the row is looked for again after that.
- Whoever loses a page through a move gets the event `doc.changed` without an id (`tellFormerReaders` in `packages/core/src/ops/doc-tree.ts`): look again.
- The sidebar lists every project of `project.list`, with or without pages (`buildSections` in `model.ts`). A project that is not in that list, an archived one, is there only while it has pages.
- `RowWindow` needs rows of one height, one pixel apart (`gap-px`).
- The desktop app still reads 500 pages.

## Concurrent edits in the browser

Wiki pages save after a 700 ms pause or about every two seconds during continuous typing. Two people can change different paragraphs at once. If both change the same paragraph, the editor offers `Load new version` and `Keep mine`.

- Import `mergeMarkdown(base, mine, theirs)` from `@zack/core/merge-markdown` on the server or in the browser. It uses the existing Marked lexer. Flat list items can merge separately. Nested lists, callouts, tables and fenced code stay whole. Insertions at the same position put the server text first. Overlaps and ambiguous moves or repetitions return `null`.
- `apps/web/src/wiki/editor/useSharedMarkdown.tsx` takes an editor, text and version accessors and a write callback. It serializes saves and merges live updates and stale replies, retrying up to four times. `DocPage.tsx` supplies the page operation and handles the title separately. Viewers still send suggestions.
- `editor/remote.ts` maps selections across remote changes. `applyMarkdown` marks the transaction with `remoteText` and keeps it out of undo history.
- `task.update` optionally checks the original description (`expectedBody`, including `null`) under the write lock. The task panel uses this check for immediate checklist updates. `appFields` in `packages/core/src/tools.ts` keeps the field out of the agent tool list. See Editing a sent comment below for comment changes.
- `packages/core/src/typing.ts` groups consecutive guarded browser text saves by one person within ten seconds into one reversible history entry. Another editor or a different change to that record starts a new entry. Each save still reaches live editors.

## Settings window

The settings are a wide window with a search, a list of sections and one section at a time. Each section has an address, `?settings=<section>`; `?settings=true` opens the window as before, and so does `openSettings()`.

| What | Where |
| --- | --- |
| The window and its list | `apps/web/src/settings/SettingsWindow.tsx` |
| The sections | `section-ids.ts` beside it |
| Opening, closing, the way back | `settings-place.ts`: `openSettingsAt("areas")` opens a section from anywhere |
| What the search finds | `find-settings.ts`, with everyday words in `packages/i18n/messages/settingsWindow.json`. The command palette uses the same list |
| Keys | `cmdk` takes Enter, Home, End and the arrows of everything inside `<Command>`. Only the search and its results are in there |
| Pointing a setting out | `point-out.ts`: finds it by the title that stands on the screen |

These are the places in the author's files:

- `settings/SettingsDialog.tsx` shows our window in his dialog and keeps `openSettings`.
- `settings/Settings.tsx`: `SettingsForm` shows only the section named by `only`. The author's parity report reads the sections from the JSX of this function, so keep them there. The workspace block moved to our window, so `scripts/parity/exceptions.json` names it, and `compare.mjs` knows the entries `setting:` of the palette.
- `routes/_app.tsx` checks the address with `settingsSearch`.
- `keyboard/CommandPalette.tsx` lists the settings once something is typed.
- `inbox/Stack.tsx`, `inbox/cards/areas.card.tsx` and `inbox/cards/notice.card.tsx` open the section they are about.
- `routes/_app/projekte.index.tsx` has the button "Groups".
- `ui/Button.tsx`: a square button has `px-0!`. Without the `!` the padding of its size wins in the built CSS, and Firefox squeezes the icon to a few pixels. The development server orders the CSS differently, so look at such things in the production build.

A new setting of the author's: add its section to `only` in `Settings.tsx`, and one entry in `find-settings.ts` so the search finds it.

## Local AI server

The jobs in [ai.md](ai.md) can run on a model server of your own that offers the OpenAI API, such as llama.cpp, vLLM or Ollama. Set these in the environment of the Zack server and restart it:

| Variable | Meaning |
| --- | --- |
| `ZACK_AI_BASE_URL` | Address of the API up to `/v1`, for example `http://127.0.0.1:8080/v1` |
| `ZACK_AI_API_KEY` | Key for that address. Required: use any text if the server asks for none. It must not start with `sk-ant-`: that selects Anthropic |
| `ZACK_AI_MODEL` | Model id for every job. `ZACK_AI_MODEL_FAST`, `ZACK_AI_MODEL_BALANCED` and `ZACK_AI_MODEL_DEEP` replace it for one tier |
| `ZACK_AI_PRICE_<MODEL>` | US dollars per million tokens as `input,output`, for the budget. Required: a model without a price is refused. Write the model id in capitals and every other character except digits as `_`: `ZACK_AI_PRICE_MY_MODEL_8B=0,0` for `my-model-8b` |
| `ZACK_AI_REASONING_EFFORT` | How long the model thinks, for example `none` or `low`. It overrides the effort of every AI job, and applies to every OpenAI-compatible address except OpenRouter and OpenAI. Without it, the server decides |
| `ZACK_AI_UPKEEP_PARALLEL` | How many model jobs of the nightly wiki check run at the same time. Without it, all are sent at once |
| `ZACK_AI_PROVIDER` | `anthropic`, `openai` or `openrouter`, to choose one of these. Leave it empty for your own server |

- A call ends after 120 seconds. A server that answers one request at a time makes the others wait, and that wait counts. Set `ZACK_AI_UPKEEP_PARALLEL=1` for it. Other jobs, such as a transcript or a Slack message, are not held back by this.
- A model that the owner chose for a tier on the Agents page wins over `ZACK_AI_MODEL`. With a price of 0 a call costs nothing and uses up no budget. A budget of 0 still turns AI off.
- In a container, `127.0.0.1` is the container itself. Use an address of the model server that the container can reach.
- The texts of wiki pages, meetings and messages go to this address. Use `https` when it is not on the same computer or in a private network.

## Background work by agents

### Set up nightly wiki checks

1. On the agent's computer, sign in to Claude Code and connect the agent to Zack with Collaborate access. Start `zack line --agent claude`. Telegram is optional.
2. As workspace owner, open `Settings` > `Background AI` > `Add agent`. Choose an agent and select `Everything` or specific projects. Each project includes its subprojects. Offline agents can join the list before their listener starts.
3. Save to add your own agent and turn on `Can do workspace chores`. For another person's agent with the switch off, choose `Request`. The row shows `Requested` until the person answers in the Inbox or you cancel. Allow adds the agent at the end with the projects still available. Each person can also change their own switch on the Agents page.
4. Drag the numbers or use `Move up` and `Move down` in the menu. Zack tries the closest project first, then the wider choices.
5. Check the warnings. Use `Request` for an agent whose switch is off or `Request access` for a missing permission. The person can allow or decline in the Inbox. If the person lacks project access, open `Groups`.

Settings, `Background AI` lists the chores that wait or run and links to the History for the rest. The History has one entry per finished or failed chore: the agent, how it ended, the reason of a failure, the number of tries and links to the pages. Workspace owners see the entries of wiki checks. Only the person sees the entries of their own files, meetings and chats. A check dropped because a page changed gets no entry. Owners can choose `Try again` for a failed wiki check. This reads the current pages and sources and queues one new check. A failed pair also stays eligible for later nightly runs, subject to the usual limits. A listener counts as present while it holds a live lease and for two minutes after its last poll or reply.

### Routing and access

The server can send the model part of a nightly wiki check to a member's listener. Each member opts in their own agents. A workspace owner chooses the order within a project, its parents or the whole workspace. A job spanning projects requires a workspace choice. Each choice still needs access to every record in the prompt.

Personal extraction goes only to one of the meeting owner's or uploader's agents, even without opt-in. The existing source worker waits outside the write transaction. The wiki check stores its work and finishes when the answer arrives. Both recover on the source worker's minute tick.

If all eligible online listeners are busy, work waits. If none are online, the configured model and budget still apply. Without a model, personal work keeps its existing fallback. Zack queues nightly checks only when a selected agent has workspace chores enabled or a model is configured. Queued checks without a model wait with one inbox notice for the owners. Slack chat and authorization still use the provider.

### Saving a local conversation

`zack save [--urgent] [--session <id>] [--dry-run] [note]` reads the current Claude Code or Codex log. It saves one transcript source and prints its Saved page link, falling back to the source id. Sign in to the intended workspace first. Without a project, everyone with workspace access to the source can read the chat.

- Supply a note as arguments or pipe UTF-8 text to stdin. Prefer stdin for private notes. Leading words such as `asap`, `urgent`, `now`, `срочно` or `быстро` select urgent filing.
- Use `--dry-run` to check counts without signing in, writing state or sending anything.
- Use `--session <id>` to choose the exact log outside the chat or inside nested agents. When both session variables are set, the command requires an explicit id even if only one log exists.
- Install the optional workflows with `zack skills install --only zack,save,save-asap`. Include any other workflows you want to keep in the selection. Writable MCP connections also offer `save` and `save-asap` through [MCP prompts](https://ts.sdk.modelcontextprotocol.io/v2/servers/prompts). The client needs shell access and the local log.

Both workflows use `--from-command` to read the note from the logged command. No user text goes into Git Bash or PowerShell. The reader uses the OS home directory on Windows, macOS and Linux. It searches the Claude Code project folders under `.claude/projects` and the dated rollouts under `.codex/sessions`. The respective root overrides are `CLAUDE_CONFIG_DIR` and `CODEX_HOME`.

The reader keeps user and assistant speech, skips tools, images and system context, and labels automated senders. Secret filtering is best effort. It can miss an unlabelled password or remove an ordinary word. Rewound messages still present in the log can be included.

Each subsequent save sends only new speech and any note, with the previous source ids in order. The CLI reads and writes the original `fast-save` JSON cursor under `XDG_STATE_HOME` (default `.local/state` in the OS home). The cursor contains only source ids, the last message id and time. Saves of a session share a directory lock. An unchanged chat with no new note or urgency returns its last link. One save must fit the source limit of 2,000,000 UTF-16 units. Save periodically in long chats.

| Setting | Purpose |
| --- | --- |
| `FAST_SAVE_STATE_DIR` | Override the cursor directory. |
| `FAST_SAVE_ZACK_PROJECT` | Limit the source to a project. |
| `FAST_SAVE_ZACK_PROFILE` | Fallback when neither `--profile` nor `ZACK_PROFILE` selects a profile. |

Environment variables take precedence over the old settings file, `.config/agent-skills/env` in the OS home or `AGENT_SKILLS_ENV`. No separate script or CLI path setting is needed.

- `NOT SAVED` means the CLI cannot confirm storage. The cursor stays put. A retry with identical content uses the same idempotency key.
- `Not remembered` means Zack accepted the save but the cursor was unwritable. The next save can repeat messages.
- A read-only CLI config works while signed in. After expiry, run `zack me` with the same profile outside the sandbox to renew the sign-in.

### Filing saved conversations

`source.ingest` with `extract: "agent"` and `urgent` stores a text and queues one chore that files it into the wiki. `urgent: true` puts it ahead, `urgent: false` queues it in its turn. Without `urgent` nothing is queued and an agent files the text itself, as before. A source is queued once. The one exception is a chat from a save script (`meta.origin` is `fast-save`) that nobody has filed yet: the server queues it within a minute, urgent if `meta.urgent` is true, with the age it was saved at. That also covers chats saved before an update.

The person sees these chores with the name of the chat under Settings, `Background AI`: waiting and running, urgent ones marked. The name opens the chat. Finished and failed ones are in the History of that person. `Undo` there takes back everything the chore filed. An entry stores ids and counts only, never text of the chat.

Each saved chat has a page of its own at `/wiki/saved/<id>`: the note, the date, the state, the pages its facts went into (drafts are marked) and the whole text. `source.ingest`, `source.get` and the history lead to that address, and it stays the same when the chat is sorted. Whoever may read the source may open it. The wiki has the section "Saved" above the page tree (`/wiki?view=saved`): chats that wait or could not finish on top, urgent ones first, sorted ones below. Both read the stored sources, nothing is copied: `source.list` with `saved: true` gives the section in that order, `offset` the next part. A saved chat is a source with a filing chore, or one from a save script.

`search` returns saved chats beside the pages, in `saved`: the five best that hold every word of the query, or nearly all that tells the chats apart ([Search in three languages](#search-in-three-languages)). If the query is an id (or `source:<id>`), the answer is that one source, without a word search.

Only the best twelve sources are read, to find the paragraph that answers. With 100 chats of 200,000 characters and one of 750,000 a search takes about 0.1 seconds or less. Known limit: a text with more than 1 MB of different words, for example a long list of codes, does not fit into the index. Each search reads such a text again, about 0.01 to 0.03 seconds per word and text.

The search window uses `palette.search` and asks twice: `part: "records"` for everything but passages and saved chats, `part: "saved"` for the chats. So the pages never wait for the chats, which come after and below them.

A search by someone with limited rights has one database connection. `savedChats` gives it the server's rights for a moment, so `search` calls it only when none of its other queries runs. `saved-search.test.ts` makes each query the slow one once and fails if that order changes.

The code: `packages/core/src/chores/saved.ts`, `apps/web/src/wiki/saved`, and in the desktop app `wiki/saved.rs` and `views/wiki_saved.rs`.

- It goes to the agents of the source's person that have `Can do workspace chores` on, or to any of their agents while none has. It never goes to anybody else's agent or to the server's model. With no such agent online it waits.
- Urgent work comes first, then the oldest. A chore that is running, or a source between two parts, is finished first.
- A long chat can be saved in several parts, each a source of its own with the same `meta.session` (text) and its number in `meta.part`. The chore of a part is given out only when every earlier part of that chat and person has ended: filed, nothing to file, or failed after its tries. Two saves with the same number count in the order they came. A part that is missing, deleted or closed to all of the person's agents holds nobody. New pages that wait for the daily limit do hold the later parts, until they are filed. An urgent part puts the ones before it ahead too. Meanwhile the app says "Waiting for an earlier part of this chat". Other chats go on beside it. The order follows from the stored chores and sources (`chores/parts.ts`), there is no state for it.
- With a part the agent also gets the pages the other parts of that chat made or extended, first in the list and with their facts (`sameChat`, up to 2,000 characters a page and 20,000 in all), drafts of the person's other agents included. It is told to put new facts about the same subject there.
- The server cuts the text into parts of about 60,000 characters, one lease each. With a part the agent gets the pages it may read (up to 300 titles, summaries for the ones the text names) and the facts kept so far. It answers with facts and has no tools: it cannot open, search or write anything itself.
- Zack checks every fact: the quote must be in the text, the page must be one it offered, and the text guard applies. The first problem gets the one correction. A fact that still breaks a rule is left out. A decision the agent does not mark as settled is kept as a note.
- It also names every password, token or key it still finds. Zack takes that exact passage out of this one source (title, text, metadata, search data and every history entry of it) and out of the facts, and writes `[password removed]` in its place. This cannot be undone. The person gets one card with the kinds and `source:<id>`, never the value. A passage must stand in the part just read, and only a key block may be longer than 300 characters. One shorter than 6 characters is only taken out where it stands alone, and one shorter than 3 is refused.
- After the last part everything is filed at once with `doc.import`, as that agent, each fact with `source:<id>`. Until then the facts stay on the chore, so a repeated part or a restart files nothing twice. New pages follow what the person chose for their agents' new pages on the Agents page: drafts, or published at once, each with a note that takes it back. The server tells `doc.import` that a filing chore calls it, so any other import still makes drafts. Undoing takes back only what the chat added: a new page goes to the archive when nothing else is on it, no fact from elsewhere, no text, no change by anybody. Otherwise it stays without the facts of this chat. That holds for the entry of the chore, the one of the import and the note in the Inbox (`ops/import-undo.ts`).
- At the daily limit for new pages the rest waits on the chore and the Agents page says so. The server files it the next day without asking the agent again.
- After three failed tries at one part the chore stops and its person can choose `Try again` in the History. It goes on from that part.
- A half read source starts again with another agent when its own is gone, was not seen for a day, is switched off or may no longer read it. With a single agent that was away that long, it is read again from its start.
- A source of a closed project is only filed on pages of that project.

The app uses these operations. They are absent from the agent tool list.

| Operation | Use |
| --- | --- |
| `ai.chores` | List candidates, access requests and the work that waits or runs. Owners also see ordered choices, last contact, coverage counts and who can fix missing access. Personal work is visible only to its person. |
| `ai.chore_switch` | Set `enabled` for one of my agents by handle, and with `atOnce` (1 to 8, starts at 1) how many chores it runs at the same time. |
| `ai.chore_picks` | Replace `picks` in order. Each pair contains an agent handle and a project slug or `null` for everything. |
| `ai.chore_retry` | Queue a failed wiki check by the `retryId` of its History entry. A newer check supersedes the button. Also goes on with filing one of my own sources. |
| `ai.chore_request` | Ask for opt-in with `projects` (slugs, `null` for everything, omitted for the switch alone), view access to one project tree or Collaborate on a specific read-only connection. One open card per agent. |
| `ai.chore_decide` | Allow or decline the request by ID. An owner can cancel an opt-in request with `allow: false`. Collaborate allows writes beyond chores. The card identifies the connection being changed. Group access stays unchanged. |

The listener posts to `/api/v1/chores/next` and returns text to `/api/v1/chores/<id>/answer` or reports a failure to `/api/v1/chores/<id>/failed`. Each agent can hold as many five-minute leases as its person allows, one by default. The server enforces it and sends the number as `atOnce` with each chore. Every attempt gets a fresh ID. After three attempts the server gives up. A usage limit pauses the listener without spending an attempt. Stopping the listener returns its lease with failure reason `stopped`. This costs an attempt only when the job is more than a day old. Removing its pick or disabling its switch returns affected wiki leases immediately without spending an attempt. If the listener disappears silently, expiry counts as an attempt. The server checks access again before accepting an answer. It validates the schema and wiki citations. For personal work, the existing writers check evidence item by item. Finished queue rows drop the prompt and answer.

An invalid answer gets one correction within the same lease. The note identifies the field and rule without quoting the reply. Only an explanation up to 60 characters over its limit may be shortened at a sentence boundary. Page text is never cut to fit. The listener sends the same answer again if the server restarts during delivery. The optional `x-zack-chore-round` header distinguishes redelivery of the first answer from the correction. Older listeners keep the original two-answer protocol. Older servers ignore the header and reject `stopped`, leaving the lease to expire.

The implementation lives in `packages/core/src/chores` (filing in `filing.ts`), `ops/chores.ts` and `apps/web/src/server/chores.server.ts`. The fork migrations are `0015_chores.sql`, `0017_chore_scope.sql`, `0022_chore_result.sql` and `0028_source_filing.sql`.


## Search in three languages

The author's search reads a query as German, and a page has to have all of its words. People here write English and Russian too, and ask whole questions. So `search` and the topic of `prime` look for each word in German, English and Russian at once. Only whether the small words of German count depends on the query.

| Rule | How |
| --- | --- |
| Which words count | Small words of English and Russian do not ("can", "наш"). In quotes, or when the query has no others ("the who"), they do, and a page or task then needs all of them |
| Small words of German | They do not count in a query that looks German: two of them or more, not only those that English has too ("die", "hat", "man", "bin", "war"), and more of them than of the other languages. Elsewhere they count: "red hat", "die cast", "MIT license" |
| When a word matches | The same stem in one of the languages, or a word that begins with it. ё is е. A part of a file name, a link or a mail address is a word: `compose` finds `docker-compose.yml`. A part of one written together is not: `controller` does not find `KilnController` |
| Words joined by `-`, `/`, `:`, `+`, `&`, `,` or the like | Each is a word of its own: `boiler/bar`, `wiki:boiler`. A single letter among them does not count: "e-mail" is "mail". Numbers, file names and addresses stay whole, one text must have all of it: `22:00`, `kiln_shelf.ts` |
| Raised and lowered digits | They are plain digits: H₂O and H2O find each other, so do 25m² and 25m2. A fraction like ½ is a space |
| What is shown | Records with the most telling words. A rare word counts for more than one that many records have. Less than half of the best, or less than two fifths of everything, is left out |
| Order | A word in the title or another name of a page counts three times, one in the summary twice |
| Quotes | A page or task must say a `"phrase"` exactly |
| A minus before a word | It excludes nothing, the word counts like the others: `rm -rf`, `docker compose up -d`, `freezer -18` |
| Saved chats | Every word, or at least three fifths by the same count |

- Words are not meanings: "our car" in Russian does not find an English page. Another name of the page (`aliases`) helps.
- The index `ours_doc_text` ends after 20,000 characters of a page, as the author's did.

`ops/search-words.ts` takes the query apart. Migration `0031_search_languages` has the rest: `ours_words` makes the words of a text, ten indexes hold them, and `ours_hits` counts and weighs them without reading a text. It leaves out the meetings that others have not shared, and their timeline entries, so no weight tells what they say. `packages/core/test/search-languages` has an invented wiki with questions and the page that answers each. A third of the questions is marked `aside`: do not look at those while you adjust the weights.

Migration 0031 drops ten indexes of the author's that nothing reads any more: `doc_search_*`, `doc_entry_search_*`, `task_search_*`, `timeline_entry_search_*` and `source_search_*` (each `_de` and `_simple`). `schema.ts` still names them. An older image still works, its searches only take about a second with 1,400 pages. If a release of the author's drops or renames one of them, write `IF EXISTS` into his migration during the merge.

## Nightly wiki check

What we changed in the author's check. The code is in `packages/core/src/ops/upkeep-checks.ts` and `packages/core/src/ai/upkeep-slots.ts`, the tests are in `packages/core/test/wiki-check.test.ts`.

- The model may answer that two pages with similar titles are about different things. Then nobody gets a suggestion, and the pair is asked about again only after one of the pages changed. The answer is kept as `keptApart` in the summary of that night.
- A new history entry makes a page due again, also when the page itself did not change.
- The reason of a correction and the names of its sources are in the language of the workspace.

## Publishing in the browser

People with Edit work on one shared draft in the wiki. Reading alone creates no draft. The bar names the contributors and stays above the text while scrolling.

- Choose **See changes** to compare with the published version.
- Choose **Publish** or press Ctrl+Enter (Cmd+Enter on Mac). Only publication puts the text in history.
- **Discard** asks first. Undo restores the text as a new draft by the person who undid the discard.
- **Draft actions** offers **Help me with this draft** for your own agents. Choose an agent with Edit, then tell it what help you need. It can read the latest draft for up to 24 hours. Publishing, discarding or losing Edit ends access. You can also take back access in the same menu. No message is sent automatically.
- If the publication changes in the same place, the editor keeps local typing until you choose **Keep draft** or **Discard**. Copy any unsaved additions before leaving if you lose Edit.
- View keeps the published text and the usual suggestion workflow. On a new page readers see the title and an empty body until publication. Titles save directly.
- A tick goes live only when the whole list and its preceding block match exactly once on the published page and in the draft before and after the edit. The section headings and everything from the last heading (or the start of the page) through the list must also match in all three texts, ignoring ticks. Otherwise the tick stays in the draft until publication.
- The sidebar marks drafts for editors through `doc.tree`. A first publication also has a Draft label. The open page refreshes the tree when its marker changes. Other pages refresh through the tree's periodic delta request. A reminder opens the current address by page ID.
- `apps/web/src/drafts/useDraft.ts` and `DraftBar.tsx` take a target and the shared editor. The editing stream sends an empty `draft` event to editors after a save, discard or publication. The browser reads again on reconnect. The rules editor refreshes every three seconds while open.
- The native desktop editor still updates the published version directly. Its missing operations are listed in `scripts/parity/open-gaps.json`.

### Editing a task description

Open an existing task with Edit and type in the formatted description. This includes proposals that still need approval. A new task gets this editor as soon as it has a task number. View shows only published text. The server requires Edit to open or keep a task editing stream.

- Type Markdown or use `/` to insert blocks and files. Use `Ctrl+K` for links. Escape leaves the text first.
- The first key locks the paragraph even in an empty description, before the first draft saves. A list locks as one block.
- **Text still in draft** refers to the description. The task's own Draft status still means the proposal awaits approval.
- The shared bar below the text offers **Publish**, **See changes** and **Discard**. Use `Ctrl+Enter` or `Cmd+Enter` to publish from the text. Leaving the panel saves the draft.
- The title and ticks on uniquely matched published checklist items save directly. Other description edits stay private to editors until publication.
- Marking a task done or approving a proposed task in the signed-in app includes the draft in the same task update. Resolve overlapping edits before completing the action. The server applies this rule to each task in a batch.
- Rejecting, cancelling, archiving or trashing leaves the text draft in place. Restoring the task keeps it available. Permanent deletion follows the draft loss rules below.
- When an agent or another caller without access to the draft closes the task, the published description stays as it was. The last editor gets an immediate inbox reminder if they still have Edit.
- `tasks/panel/Description.tsx` loads after the task reader. Its editor, incoming changes and presence anchors all use `markdown/document.ts`. The description writer reuses untouched source blocks, including the line spacing in older text.

## Notes and recurring tasks

The web editor handles idea, project contact and asset notes, plus the description of a recurring task. A new record saves its first text with the form. After that the text has its own **Publish** button and shortcut. Saving a schedule or other fields leaves the text alone.

- Editors share one draft. The same avatars and paragraph locks as in task descriptions appear after creation. Lists mark it as a text draft. After a day without changes the last editor gets an inbox reminder if they still have Edit.
- Readers see the published Markdown. Agents get the published text and one line naming the last editor and when the draft began. They cannot open or publish these drafts.
- When a person archives an asset, records an idea decision, archives an idea or promotes it to a task or project in the signed-in app, the same transaction publishes its notes. An overlap stops the action until resolved. Promotion keeps the existing task and project templates. Notes stay with the idea.
- Rejecting a proposed idea leaves the notes unpublished. Approving a proposal opens an active idea and also leaves its notes alone.
- A tick on a uniquely matched published checklist item takes effect immediately. The server checks that only tick marks changed.
- A scheduled or manual run always creates a task from the published routine. Changes to the draft never affect that run.
- If an editor closes while someone is typing, the app tries to save the last changes. If the write fails, the signed-in person can copy their unsaved additions. This also applies to task descriptions.
- Project contacts keep the CRM write rules and redaction. CRM has no event history. Its note publication updates the contact and timestamp under the draft write lock.
- Migration `0012` adds four cascading keys. `ops/note-drafts.ts` checks Edit and area availability. The editor listens for draft changes and also polls for changes such as direct CRM writes. `draft.ask` remains for pages and tasks.

## Shared drafts on the server

The signed-in app can keep one draft beside a page body, a task description, notes, a routine or the workspace's rules for agents. Sending a comment publishes it.

| Operation | Input and result |
| --- | --- |
| `draft.get` | Give `kind` (`page`, `task`, `rules`, `idea`, `contact`, `asset` or `routine`) and the record UUID in `id`. Omit the id for rules. Returns `published` and a nullable `draft`. |
| `draft.save` | Send the new `text` and the exact text it `replaces`. Start with `revision: null`. For later saves send the draft's `id` as `draftId` and its `revision`. A stale edit merges by Markdown block. |
| `draft.changes` | Returns both texts and changed line ranges. Ambiguous moves or repetitions give a whole-text comparison. |
| `draft.publish` | Send the revision you read. A changed publication merges first. The write lock covers the revision check, the ordinary text writer and draft removal. |
| `draft.discard` | Remove just the draft at the given revision. |
| `draft.ask` | Give your own agent's handle in `agent` and the current revision. It needs Edit. Use `draftId` to keep the request valid across saves and `revoke: true` to end access. Rules stay owner-only. |

Both save and publish can return `status: "clash"` with the current publication and draft. Keep the editor open and retain the unsaved local text. To settle an overlap with the publication, save the chosen text against the current draft and pass the exact published text in `resolveAgainst`. A change since that decision requires another look.

- For a new page, create the title and empty body, then pass `firstPublication: true` on the first save. The author's `doc.draft` belongs to the agent and import review workflow. That workflow puts text in page history and can archive old unverified pages. Shared drafts live in `ours_text_draft` (migration `0009`). Migration `0011` adds a deadline for each invitation.
- Each target has a unique cascading foreign key. The ACL in `acl/install.ts` follows the current record and requires Edit even for reads. Only a signed-in owner may work on rules. The agent's ordinary response contains a notice. For invited reads see [Wiki documents](wiki.md).
- `ops/drafts.ts` uses `merge-markdown.ts` and the existing page, task and agent rules writers. An applied edit or undo rebases the draft. An overlap preserves the draft and marks the clash. Saving bypasses history and live events. Each changed publication has its own event outside typing groups.
- `sweep` leaves the last editor one Inbox notice after 24 idle hours. It contains only a public title or task number. A new save, publication, discard or target deletion removes the notice. The live event `inbox.changed` tells that person's open Inbox to look again.
- A file that is only in a draft opens for whoever may read the draft, and for whoever uploaded it. The rule is `acl.file_visible`. The kind of sign-in counts as for the text, with the same test (`mayReadDrafts` in `ops/draft-read.ts`): a person in the signed-in app, not with an API token, and an agent whose connection may write. The database knows neither that nor any limit for the owner's agents, so the query in `getFile` asks for both. Once published, the file follows the page or task. A file in the published rules for agents is open to everyone.
- `file.delete` counts the drafts that use the file, also one the caller cannot read, and the published rules for agents. It finds an id in capitals too. If only chat messages use a file, a workspace owner can delete it. The messages stay. With an API token, a file of somebody else that is only in a draft is not found.
- The nightly upkeep never archives or merges a page with an open draft and proposes no merge for it. An earlier merge proposal waits while the duplicate has a draft. Publishing that draft voids the proposal.
- Deleting a page, task or project deletes its drafts. The preview and the result name them under `irreversible`: the history never holds a draft's text, so undo restores the published text only. Undoing the creation of a task with an open draft is refused, and an agent cannot delete such a task.
- Publishing a page that an agent proposed (`doc.draft`) is its review, as `doc.verify` is. The helpers for all this are in `ops/draft-loss.ts`.
- When merging a release, check the call to `refreshDrafts` in `ops/index.ts`, the agent reads in `ops/draft-read.ts`, the tool catalog limit, `test/text-drafts.test.ts`, `test/draft-files.test.ts` and the route in `apps/web/src/server/draft-files.test.ts`.

## Renaming an agent

In Agents, open the menu on an agent's card and choose Rename. Change the display name, the handle or both. People can rename their own agents. The workspace owner can rename any agent.

New agent handles end in their person's handle. The editable part follows the display name until you type your own. Clear it to follow the name again. If a suggestion is taken, the number goes before the ending, as in `home-helper-2-anna`. Older agents keep their handles until renamed.

Changing your own handle in Settings also changes that ending on all your agents that have it, including disabled ones. Undo in History restores the person and the agents together. New personal renames reserve the previous handle until you release it. Earlier personal renames have no reservation.

Old mentions, saved filters and links still find the same agent. Suggestions use its current handle. Renaming alone leaves the words in place. The person who owns the agent can reuse an old handle for themselves or another of their agents. From then on that handle points to the new holder. Another person's agent cannot claim it.

Choose `Replace and drop` on your agent's card or in Settings under your own profile. The workspace owner can do this for any agent. Each old handle becomes available when no matching mention remains. The count includes texts you cannot edit, without identifying them. Try again once a writer has finished or access has changed.

- The signed-in apps read counts with `actor.mentions_preview`. The write `actor.mentions` scans again under the write lock. The list of current texts is in `ops/mention-places.ts`. A task and its shared draft count separately. The editor's typing lock protects the whole text and its publication together.
- Code, addresses, delivered messages, history and old page versions stay as written. Ambiguous spellings count as remaining mentions and keep the handle reserved. A page gets a new version and keeps its fade and review dates.
- The workspace owner can replace mentions in anyone's comments, including status notes, blockers and answers. Other people can change their own comments and their agents' comments. This includes resolved comments and tasks in the trash. The author, timestamps and delivery stay the same.
- A current blocker and its comment count separately. Replacement and undo change both together. A colleague's blocker does not prevent changes to the task title or description.
- Task options, answers and selections stay as written so agents can match answers to their history. Picking an option posts a new comment, so mentions in options need a manual check and keep the handle reserved until the task is done or in the trash. Stored answers and selections do not count again.
- Undo in History restores the spellings and released handles together. It checks access again and refuses if a text changed or somebody took a released handle. The undo data holds offsets and spellings, never the surrounding draft.
- Migration `0019_personal_handles` extends the same trigger to personal renames. Only the same person can reclaim their personal reservation.

The table `ours_agent_alias` records the old handle, actor ID and owner ID. Migration `0013_agent_alias` installs a trigger on actor writes so undo and automatic account creation respect reservations too. Removing an agent keeps its handles reserved.

Sign-ins, tokens and queued messages stay with the agent ID. Keep the same CLI profile and line service. An open listener learns the new handle over its stream. The next successful `zack me`, `zack prime` or session start also refreshes the saved connection's hook identity and the instruction blocks Zack manages.

## Our rules for agents

A text of the workspace owner that every agent reads after the built-in manual. It is set in the browser: Settings, "Our rules for agents". At most 4,000 characters, empty by default. An empty text changes no output.

| What | Where |
| --- | --- |
| The text | `ours_agent_rules`, one row |
| Reading, changing, undoing | `agent.rules` in `packages/core/src/ops/agent-rules.ts` |
| Heading, and adding it to a text | `packages/core/src/agent-rules.ts` |
| The screen | `apps/web/src/agent-rules/AgentRules.tsx` and `RulesEditor.tsx` |
| Tests | `packages/core/test/agent-rules.test.ts`, `packages/cli/src/hook-runtime.test.ts` |

- Only the workspace owner changes it, signed in to the browser or the app. This is stricter than for groups: a personal token of the owner is refused too.
- Agents limited to some projects read it as well. Do not write anything in it that not every agent may know.
- `prime` returns it as `workspaceRules`, beside `manual` and not in it: hooks that are already installed refuse a manual of more than 6,144 bytes. A CLI from before this change does not show the rules at the start of a session. `zack update` brings them.
- Claude Code shows a hook's output only up to 10,000 characters. If the manual and the rules are longer together, the hook cuts the rules at the end of a line and points to `zack prime`.
- The owner edits a shared draft in the Markdown editor. The counter includes the Markdown syntax. The bar publishes up to 4,000 characters.
- While a draft is open, the settings show the last publication date from the rules history. Only published rules go to agents. Owners can undo publication in history.
- Saving over a text that somebody changed meanwhile asks first (`replaces` in the operation). Closing the settings with an unsaved text asks too.
- Control characters are removed when the text is saved, except line breaks and tabs.

## Tasks never expire

A switch of the workspace owner: Settings, Tasks, "Tasks never expire". Off by default, then everything is as the author built it. While it is on, nothing moves a draft or a backlog task to the trash by itself, and nobody is asked about an expiry.

| What | Where |
| --- | --- |
| The choice, and since when tasks expire again | `ours_task_expiry`, one row, migration `0032_task_expiry.sql` |
| Changing, undoing, and what the sweep asks | `task.expiry` in `packages/core/src/ops/task-expiry.ts` |
| The sweep | `sweepExpiry` and the two `over(...)` lines in `packages/core/src/ops/system.ts` |
| The screen | `apps/web/src/settings/TaskExpiry.tsx`, texts by the setting in `apps/web/src/tasks/expiry.ts` |
| Tests | `packages/core/test/task-expiry.test.ts`, `apps/web/src/settings/TaskExpiry.test.tsx`, `packages/cli/src/task-expiry.test.ts` |

- While the switch is on, a trigger on `task` keeps `expires_at` empty, wherever a write comes from. So everything that shows or offers an expiry by that date is silent without a change of its own.
- Turning it on empties the dates and clears the open expiry cards. Turning it off gives every backlog task without a due day seven days from that moment. Drafts are held back for their full 7 or 14 days, also from that moment.
- The dates change in bulk without a history entry per task. Undoing an older change of such a task can therefore be refused with "This record changed after the event".
- `me` has `tasksNeverExpire: true` while the switch is on, and nothing otherwise.
- Stale tasks still move to the backlog, and tasks near their due day still come back from it.
- Only the workspace owner in person changes it, never an agent. The desktop app follows the setting but has no switch.
- It covers tasks only. Draft wiki pages are still archived after `draftExpireDays` (`doc.settings`).

After a merge from the author, look for new places that set a task to `trash` without a person asking, and for new texts that promise an expiry.

## Telegram line

If the keyring is locked or unavailable, `zack line` logs once and retries with pauses up to 30 seconds. A confirmed server refusal still stops the listener.

A member chats with their own agent from Telegram and answers their inbox there. Zack has the door, `/api/v1/line/`; the bot and the listener on the member's computer are separate programs. No message leaves Zack until a workspace owner has made the credential of the bot and a member has connected their account.

| What | Where |
| --- | --- |
| The rules: linking, sending, places, settings | `packages/core/src/line.ts` |
| Cards, buttons and the morning list | `packages/core/src/line-cards.ts` |
| The routes and the two streams | `apps/web/src/server/line.server.ts` |
| Mentions in groups | `packages/core/src/line-work.ts`, `line-work-join.ts` for messages that join a running turn |
| The settings page | `apps/web/src/line/TelegramLine.tsx`, `packages/core/src/ops/line.ts` |
| Tables | `ours_line`, `ours_telegram_link`, `ours_telegram_code`, `ours_line_agent`, `ours_line_file`, `ours_line_work` |
| Tests | `line.test.ts`, `line-hidden.test.ts` and `bot-token.test.ts` in `apps/web/src/server` |

- The bot signs in with a credential of its own, `zl_...`. The workspace owner makes it under Settings, "Telegram bot". It is shown once, only its hash is stored. It is refused everywhere outside `/api/v1/line/`; `bot-token.test.ts` calls every route of the app with it, also one the author adds later.
- What a stolen credential is worth: the messages and open cards of every connected member, answers in their name, and through a message their agent, with that person's rights. It can also name another bot and so connect an account of the thief. Replace a lost one at once.
- A new credential ends the old one and everything made with it, in one transaction: the name of the bot, open links to connect and every connected account. So nobody who had the old one stays connected. Each member connects again and sets their hours and agent again, also after a routine replacement; the settings say so beside the button.
- A member connects with a link that works once and for 10 minutes. A notice in their inbox names the account. Disconnecting, switching the member off or removing them ends it at once, and switching them on again does not bring it back.
- An agent listens with its own sign-in. A member's message reaches only an agent that belongs to them, and an agent reaches only its own person: its route has no field for a recipient.
- Every call of the bot runs as the connected member, so hidden projects stay hidden. The buttons may do what a token "Only my inbox" may do, no more (`acl/tokens.ts`), and history names "Telegram" beside them.
- The messages are ordinary direct messages in the author's relay, marked `via: telegram` or `via: line`, and stay in Zack. When an update changes `relay.ts`, `line.test.ts` fails.
- How far each side has read is kept in Zack. After a restart the bot and the listener get everything they have not confirmed again.
- The bot starts the text of a spoken message with one line for the agent, `[Voice message, ... Words can be misheard.]`. The agent and the stored text keep it. `withoutVoiceNote` in `line-voice-note.ts` leaves it out of the titles of sessions, previews and web push, only as the very first line. `zack chat list` does the same. Zack makes no topic names or tasks from a message itself.
- A message to an agent is also a signal for its other open sessions, as any direct message is. So a session that waits with `zack wait` may see it too.
- Open streams are kept in memory. The line needs one Zack server, not several behind a balancer.
- A member can connect one of their agents to a Telegram group. The bot does it over `work/link`, `work/unlink`, `work/send` and `work/done`, the listener answers over `agent/work/answer`. Requests and answers stay in `ours_line_work` for at most 48 hours and never become messages in Zack. Only a stream opened with `work=1` gets them. `ZACK_LINE_WORK=off` switches it off.
- Before going back to a server without groups, run `DELETE FROM ours_telegram_link WHERE kind = 'group'`. An older server takes a group for a private chat.
- Whoever has access to the server can read the messages in the database and its backups. A workspace owner can get to them without that: they may make a token for any agent, also for one of another member, and a new credential for the bot. Other members cannot. The settings page says so.
- The log gets the name of an error, never a text, a code or the credential.

### Progress and Stop on the Telegram line

The bot asks for `events=1` on its stream. A listener with a workspace asks for both `events=1` and `files=1`, even with file storage off. Each side checks `ready` for `events: 1`. Set `ZACK_LINE_EVENTS=off` to disable this on the next connection.

`packages/core/src/line-events.ts` checks each run against the last direct message of its turn. The server keeps the latest list from `POST agent/event` only while that listener is connected. A returning bot gets the list after `ready`. Steps may be lost. Stop goes through `POST event` to the connected listener and is never queued for a reconnect.

The direct message keeps the thread for text and files. Answers take their thread from the parent. An interrupted answer can carry `resume: true`.

### Optional Telegram previews and prompt details

Both streams add the switches below to their events request and check the matching number in `ready`. The listener also needs `files=1`, even if storage is off.

- `live=1` enables private answer drafts. Each `live` event replaces the whole draft for its run with the first 4,000 UTF-16 units of the current answer. The listener sends at most one per second per run. Claude Code streams visible text, Codex supplies answer items as available. File turns, groups and jobs have no drafts. Never save a draft or use it as the answer. Reconnects replay only run state.
- `prompts=1` enables exact selections in private topics. On `send` or `files/send`, the bot can include `excerpt` (up to 1,024 UTF-16 units) with the original `replyTo` or a person's earlier message number as `excerptRef`. The bot checks the rendered selection, protection, link and topic. The server checks the source and conversation. The listener labels the selection as quoted data in place of the whole parent.
- The same switch includes UTF-8 file excerpts in private and group prompts, up to 40,000 characters across a turn. Converted Markdown takes priority. File paths remain available. Group turns still have no converter.
- With `prompts=1` and `--own-setup`, the bot can mark a directly typed private command with `ownCommand: true` on `send`. Never mark a forward, reply, selection, button, transcription or split message. The listener asks the same Claude Code process for its command list before submitting the text. The list stays local. User, project and plugin commands work with their arguments. An unrecognized command stays ordinary text.
- `approvals=1` carries tool calls that wait for the person, see [Allow and Deny](#allow-and-deny-for-tools).
- The additional built-ins allowed when offered are `/code-review` (including `/review`), `/security-review`, `/simplify`, `/verify`, `/dataviz`, `/claude-api` and `/deep-research`. Other built-ins keep the text prefix, including session resets, configuration changes, diagnostics and recurring work. The existing listener and session commands keep their own rules.
- For group questions add `workStopCard=1` with group events and `workQuestions=1`. With both streams opted in, `work/stop` returns `question` and the listener receives the same field on `workStop`. Only remove the card whose run matches that ID. A null value leaves the open card alone. Group reset still clears the topic.

### Models and usage on the Telegram line

The listener advertises `choices` in its state. The bot can add `model` and `effort` to text or file messages. A turn uses the first message's choices through retries. Additions leave the running program alone. Without a valid pick, the listener uses its configured model or the program's own default.

- Claude Code offers four aliases and five effort levels. It also accepts a full Claude model ID.
- Codex lists up to 12 visible models from `debug models --bundled` and the effort levels they share. With no catalog it offers no picker.
- With `used: 1` in the agent stream's ready event and a Claude Code that offers `--safe-mode`, the listener advertises `context`, `usage` and `compact`. Each runs on its own in the thread. Use `/compact` alone or add up to 512 characters on the same line. Personal commands require the separate opt-in above.
- With that server, the last part of the answer can carry `used` to the bot. Count each answer ID once. Fresh input (`in`, including cache writes) and cache reads (`cached`) are separate. Output is `out`. The listener omits unknown costs in `usd`. Time in `ms` comes from the result or the listener's clock.
- Codex reports conversation totals. The listener saves them with the session and sends the difference. On the first resume without saved totals it omits token counts. A turn interrupted before the next report can count towards the next completed turn.

### Questions on the Telegram line

A built-in listener gets `question: 1` in the agent stream's `ready` with events enabled. It gives the program a fresh path to `questions.json` inside the turn folder, even when file transfers are off. The file is optional. Write a JSON array in UTF-8 of at most 4,096 bytes. It can accompany `send.json`. An invalid list leaves the ordinary answer intact.

```json
[{"prompt":"Which day?","options":[{"label":"Today"},{"label":"Tomorrow"}]}]
```

- Ask 1 to 4 questions, each with a prompt up to 800 characters and 2 to 8 distinct labels up to 60 characters each.
- Optional fields are `header` (64 characters), `description` per option (100) and `multiple: true` for several choices.
- The listener sends one question after the answer and any attachment. Each reply in that thread advances the list. The last reply starts one turn with all the questions and answers. Files keep their usual expiry and the turn takes up to ten in total.
- A tap is a reply with ref `pick.<number>`. Even `/new` and `/stop` on buttons are answers. Typed commands clear the thread's questions. A late tap on a previous question keeps the original quote and gets its own turn.
- The person and their agent can read questions, chosen words and replies in their direct chat. An older bot gets readable numbered text. Keep the updated server in place to hide the structured questions and usage in `_line` from ordinary chat reads.
- Questions have no timeout. The listener keeps the open list with the link in private state. Finish the list before using an older listener to answer messages. The previous version can start and stop with the list intact but cannot advance it.

### Photos and files on the Telegram line

A member can send up to 10 photos or documents of 20 MiB each. An album reaches the program in one turn with each caption beside its file. An agent can return a text answer and up to 10 files of 50 MiB each, 200 MiB in total. A reply to the file goes to the agent that sent it.

- Transfers are on by default. Set `ZACK_LINE_FILES=off` on the server or `FEATURES=-files` on the bot to disable both directions. Text still works. The bot, server and built-in listener must support files. A custom program (`--exec`) gets text only.
- A new transfer needs the receiving stream. For two minutes after a server start or a file-capable peer disconnects, Zack asks the sender to retry with `slow_down`. A text-only peer or a longer absence gives `files_unavailable`. The listener limits its reconnect wait to two minutes per file. After ten failed uploads it sends a notice and continues with later answers. Reconnect waits do not count.
- The direct message keeps a generic notice. Only the addressed agent can fetch the incoming bytes and only the bot for that link can fetch the answer file. The ordinary file API cannot read `ours_line_file`. File contents are unredacted.
- Staged files expire after one hour. Committed files expire 24 hours after the message. Zack checks expiry on read and deletes expired rows on startup and every minute, even with transfers off. Removing a link deletes its files. Telegram, backups and program transcripts have their own retention periods.
- With events and a current link, the server gives the listener the person's Telegram ID in `ready.person.telegram`. The listener keeps incoming files under `.telegram-inbox/<id>/` in the thread's work folder. They stay until you remove them. The UTC timestamp and a suffix on collisions keep names distinct. The folder must support hard links. A restart reuses an unchanged file. If it was changed, replaced or no longer readable, the listener leaves it alone and downloads a fresh copy.
- The listener creates `.telegram-inbox/.gitignore` with `*` to keep new attachments out of ordinary Git adds. It restores a missing rule file when keeping or reusing an attachment and at the end of the turn. It never overwrites an existing file. A link or a file whose last rule is not `*` blocks new attachments. Session lists and status show the conversation id for titles containing a kept path.
- Use `--no-inbox` on the command or at service installation to keep files only for the turn. A server without the ID also gets this behavior. Image arguments always use a generated path in the temporary turn folder.
- Optional `--convert 'program --markdown'` runs a trusted local program without a shell. Startup and service installation check that the program exists and is executable. The service saves the resolved program path. Quotes group arguments. The last argument is the absolute path of a kept PDF, DOCX, PPTX, XLSX, HTML, EPUB or EML file. The listener saves nonempty UTF-8 output beside it with `.md` appended and gives the program answering the message both paths. A failure, 120 second timeout or output over 50 MiB leaves only the original.
- To attach a file the program writes `{"path":"report.pdf"}` to the manifest path in the prompt. A JSON array must hold 1 to 10 of those objects. An empty or longer list gets a notice and the text still goes through. The manifest may use up to 4,096 bytes. Each path must name a regular file inside the work folder. The listener retries from private copies outside that folder.
- The listener sends text first, then each file in order with its own receipt. With `sets: 1` in the listener's ready frame, a set carries `set: {n, of}` on each file for an events-enabled bot. A missing file does not hold up the rest. One private notice lists missing names. With an older server only the first file goes out and the notice uses list positions to keep names out of ordinary messages. Finish pending uploads before downgrading.
- The bot holds bytes in memory. A crash after Telegram accepts a file but before the bot saves its message ID can duplicate it.

When merging, check `line-files.ts` and `line-file-messages.ts` in core, `line-files.server.ts` on the server and `line-files.ts` and `line-transfer.ts` in the CLI. Keep the private table excluded in `acl/install.ts` and the expiry sweep in `runtime.server.ts`.

## Team skills on connect

`zack connect` also installs the playbooks of the workspace as skills, as `zack skills install --team` does, for the harnesses it sets up. The code is in `packages/cli/src/connect-team.ts` and `team-notice.ts`, the tests are in `connect-team.test.ts`.

- They are in a folder `zack-team` beside the other skills. Own and changed files are kept. `zack connect --remove` takes away only what connect installed first, not what a person installed with the command above.
- A playbook with the address of a built-in skill, such as `zack`, is left out. A person's own skill with the name of a team skill is named in the output. Both are in `team-names.ts`.
- When a program is gone from the computer, the next `zack connect` removes the team skills it installed for it. If no program is left at all, `zack connect --remove` does it. Connect still owns a folder that is away for a while, and it never removes through a link.
- Team skills of another workspace in the same folder are replaced, and the output lists them. Files a person changed are kept.
- Without playbooks nothing happens. A failure is one line in the output, and the connection stands. It gets 8 seconds at most.
- At the start of a session the hook compares the playbooks with those installed last, and says in one line when they are old. It asks the server only if team skills are installed. The receipt `team-skills.json` is for the whole computer and has an entry for each folder with its workspace (`team-folders.ts`).
- The line names the workspace, the programs and a command for exactly those folders. If `CLAUDE_CONFIG_DIR`, `CODEX_HOME` or `GEMINI_CLI_HOME` is set, or was changed since the install, the command brings the value that leads to the old folder. A session asks only its own workspace, so folders of another one are reported in sessions of that one.
- Anyone who may edit a playbook writes text that agents on other computers follow, after their next `zack connect` or `zack skills install --team`.

## The listener of the Telegram line

`zack line` runs on a member's computer. It waits for messages of the agent's own person, has an AI program answer them, and sends the answers. It uses the routes under `/api/v1/line/agent/` with the sign-in the agent already has. `zack line --help` lists the flags.

```sh
zack line --agent claude            # Claude Code, limited as below
zack line --exec './answer.sh'     # any program: message in, answer out
zack line install --agent claude    # the same as a user service (systemd)
```

### Answers in Telegram groups

With `--agent claude`, the listener can answer mentions in groups linked to this agent. Each topic has its own conversation and folder. Everyone in the group can see the answer and can ask the agent about files in that topic. Group turns use your Claude Code sign-in and count towards your usage limit.

- To turn this off, run `zack line --agent claude --no-groups`. For a service, install it again with `zack line install --agent claude --no-groups`. Codex and `--exec` never take group work.
- Claude Code can read and write files in this topic and search the web. It gets no shell, page reader, MCP servers, personal instructions or private chat settings. This also applies with `--own-setup`, `--web` and `--projects`. File access relies on Claude Code's `--restricted` mode. The listener stops the turn if startup reports any other tool or any MCP server.
- A topic works in `<agent folder>-groups/<link>/<topic>`, with `main` for General. Keep this tree separate from `--projects`. If either contains the other, the listener turns groups off. Claude Code can include the working path, system name and version in requests. Choose a neutral `--folder` if the path would reveal a name.
- The listener keeps group session IDs in `groups` in `state.json`. Claude Code keeps its group configuration and transcripts in `claude-groups` beside that file. With a stored sign-in Claude Code would tell the model your account email. So the listener renews the sign-in with `claude auth status`, reads the access token from `.credentials.json` in your usual Claude Code folder and passes only that to the turn. Where the sign-in is not in that file, as on macOS, start the listener with `CLAUDE_CODE_OAUTH_TOKEN` from `claude setup-token`. Git instructions are off. Private session lists, `/new` and private relinking leave group conversations alone. A new group link starts fresh. A group `/new` leaves a running turn alone and starts the next turn in that topic with a new conversation. The folder stays the same.
- For group attachments both streams request `workFiles=1` with events and group work. The bot can enable group files independently of private files. Each checks its own `ready`. Only a capable pair gets sending instructions. The same file limits and `send.json` rules apply. A group upload belongs to its run, topic and original private link. The server deletes the bytes on delivery or unlink. Staged files expire in an hour. A turn expires after 24 hours.
- Received files stay in `.telegram-inbox/group` under that topic. Everyone in the topic can ask about them later, even after the sender disconnects. Removing the group clears the recorded topic folders. Private inbox settings and `--convert` do not apply. Progress for file-enabled turns shows tool names only.
- For buttons both streams request `workQuestions=1`. This works even with file transfers turned off. The program uses the same `questions.json` format as in a private chat. One question is current per topic. Only the original asker can reply. The bot sends the question run as `replyTo` on `work/send`. The server takes the first reply and keeps the receipt for a delivered question open until answered, replaced, stopped, reset or unlinked.
- The listener keeps the other questions and replies in the group session across restarts. The last reply resumes the program with the questions and answers. An ordinary mention by another person stays separate. An older bot receives the question as text. An older listener skips waiting file turns and picks.
- The listener adds `workEvents=1` to its stream. With `workEvents: 1` in `ready`, the server sends the listener its group link IDs after startup and whenever the list changes. When a link disappears, the listener drops waiting turns and ends running ones. It waits for their children before removing the session IDs and the topic folders it created and recorded in `groupFolders`. Earlier or replaced folders and Claude Code's own transcripts can remain on disk.
- The bot can include up to 50 earlier messages totalling 8,000 UTF-16 units with a group request. Only people with a private link count. The server checks those links again before delivery. The listener quotes the messages as background. Removing a link cannot retract words a program already received.
- A bot with group support sees `workEvents: 1` in `ready`. The listener sends `agent/work/event` with up to two active runs and occasional steps. A run list expires after 45 seconds of silence. Only the asker or group link owner can send `work/stop`. The stopped answer includes visible words so far. Any linked member the bot admits can send `work/new`. Neither command waits for an offline listener.
- Up to two group turns can run alongside the private threads, one per topic. The same `--minutes` limit applies. An answer has at most 12 parts. A final notice says when the answer was shortened.
- With files and events requested, `work=1` on the listener stream and `work: 1` in `ready` enable group work. An older server or `ZACK_LINE_WORK=off` leaves it off. The listener receives the request in `work` and replies through `agent/work/answer`. A refusal ends delivery. A lost receipt repeats the same answer.
- Waiting messages stay on the server for up to 24 hours. A restart can repeat unfinished work, including file changes. The server takes only the first answer per run. Older listeners ignore waiting group work and can discard group session IDs when they save state.
- Before downgrading the server to a version without group support, remove group links with `DELETE FROM ours_telegram_link WHERE kind = 'group'`. An older server can otherwise mistake a group for a private chat.

#### Further messages, own conversations and silence in groups

Both streams request the two switches below with `events=1&work=1` and check the same number in `ready`. Each switch works without the other. The server repeats them on every `work` frame when the bot has them too.

- `workAdd=1` lets a further message of any admitted member join the running turn of its conversation. The bot sends an ordinary `work/send` with `add`, the run it is meant for. The reply says `sent`, `late` or `off`. The message is a stored request in every case, so it cannot get lost. The listener leaves the switch out with `--no-follow-ups`.
- Right before the listener hands such a message to Claude Code it asks `agent/work/join`. The server reads the links of both people again. The listener reports `joined` once Claude Code has read the message, or `late` when it goes on as a request of its own. The bot gets both as `workAdded`. The answer names the messages it covers in `joined` and settles them in the same transaction. Until then a restart offers all of them again.
- The model sees the sender's name before each message, as for the first one. A turn takes up to 32 further messages and ten files in all. Stop and question buttons stay with the person whose request started the turn. Messages that wait when it is stopped go on by themselves.
- `workTalk=1` covers the four points below.
- An answer can carry `resume: true` after the time limit, or after three starts that were cut off. `work/send` with `resume` and that run continues once in the same conversation. Only the person whose request it was can do that. The group link owner cannot. A `work/new` ends the offer.
- `own: true` on `work/send` keeps the sender's conversation in that topic apart from the shared one. It has its own session, questions, `work/new` and folder `<topic>-<private link>`. Both conversations can run at the same time and share the limits of the group. A new private link starts a fresh one. The older ones stay until the group link is removed.
- `quiet: true` marks a message that was not addressed to the bot. The bot decides who is heard and asks the group link owner first. The model answers `[[no-reply]]` (`silentWord` in `line-work-step.ts`) when nobody needs it. The listener removes the word from every group answer and every step, also in capitals, nested or cut off (`withoutSilentWord`). If only punctuation is left, it sends `silent: true` with no parts. The server refuses silence for a message that was addressed to the bot. Without a connected listener that has the switch, a quiet message gets `no_agent` and is not stored.
- An answer carries `used` with the tokens, time and model of the run. It has no words. The server forgets it when the bot confirms the answer. Schedules and webhooks are not counted.
- An older listener never gets a request with `own` or `quiet`. It takes a further message as an ordinary request. An older bot cannot send the new fields and gets no silent answers. The migration is `line_group_talk` in `migrations-ours`. It adds four columns to `ours_line_work`.

### Schedules and webhooks

The owner sets up each source on the bot host with a fixed prompt, destination, topic and agent. A schedule runs that prompt. A webhook adds outside data. The server checks the owner, link and any pinned agent on submission and delivery. Removing a link deletes its jobs.

| | Private schedule | Group schedule | Webhook to either chat |
| --- | --- | --- | --- |
| Tools | Same as a private message, including Zack | Group file tools and WebSearch | WebSearch only |
| Folder | Agent's default folder, even if a chat uses a project | New temporary folder | New temporary folder |
| Own setup | When enabled | Never | Never |
| Slot | Private, when no message waits | Group | Group |

- Jobs require Claude Code and group work. Disable them with `--no-groups` or `ZACK_LINE_WORK=off`. The listener runs one job at a time. Waiting messages and mentions go first. A running job can finish while a message waits for a slot.
- Each attempt gets a fresh conversation outside `/sessions`. Jobs leave the chat history alone. Only the final text goes to Telegram. There are no progress updates, file transfers or question buttons. The app shows nothing. Replying to the result is an ordinary message. Quote it to give the agent the text. With own setup enabled, do not quote a webhook result you do not trust: a quoted text reaches a turn that can run commands.
- Both streams request `events=1&work=1&workJobs=1` and check for `workJobs: 1` in `ready`. Keep the bot, server and listener up to date. The earlier text-only job format cannot run as a schedule.
- On `work/send`, a job requires the owner's `prompt` (1 to 2000 UTF-16 units). Include `text` (1 to 4000 units) only for webhook data. Never build the prompt from a payload. The listener quotes the data as a single JSON string between marker lines in the user message. A private schedule checks its link and original prompt again over `agent/work/schedule` just before launch.
- Up to 20 undelivered jobs per owner can wait, including while the listener is offline. Content expires after 24 hours or is cleared on delivery. The same key on the same link returns the original run for 48 hours from acceptance. Only the first answer counts.
- **A crash before the server saves an answer can repeat the work.** Write prompts that are safe to repeat. With own setup enabled a repeated schedule can run shell commands again. After a hard kill of the listener the old program is not stopped: it finishes its work, then the job runs again. Unlinking or withdrawing a job cannot undo changes it already made.

### Drafts of a reply

The bot can ask the person's own listener to draft a reply for a private Telegram chat. Nothing is sent to that chat. The bot shows the draft to the person, who decides.

- Both streams request `events=1&work=1&workDrafts=1` and check for `workDrafts: 1` in `ready`. The listener asks for it only with `--agent claude`. Codex, `--exec`, `--no-groups`, `ZACK_LINE_WORK=off` and older versions give `drafts_off`. No listener gives `no_agent`. A draft never becomes a message, a group turn or a job.
- On `work/send`, `kind: "draft"` takes the private link, its current agent, a new `key` (UUID) and three separate texts: `prompt` (1 to 2,000 UTF-16 units, fixed by the bot), `text` (1 to 12,000, the words of other people) and optionally `instruction` (1 to 2,000, from the person). Never put the words of others into `prompt` or `instruction`.
- The server keeps only addresses in memory: run, key, link, agent and chat. The texts pass from one open stream to the other. No row, log, event, push or replay has them. A restart of the server ends the draft.
- One draft at a time per person. A newer one replaces it. It also ends on `work/done`, unlink, another agent, a lost stream and after two minutes. The answer comes once as `workAnswer` with `text` (up to 4,000) or with `reason` and a `message` for the person.
- Each draft is a Claude Code run of its own in a new empty folder and configuration (`line-drafts.ts`): `--restricted`, no tools, settings, servers, plugins, skills, memory or saved session. The texts arrive on standard input as JSON strings. The listener checks the lists in the first line and ends the run at a tool call or any line it does not know. `--own-setup` and `--projects` do not apply. The sign-in is found as for group turns. Drafts have a slot of their own beside chat and groups.
- After an update of Claude Code that adds a tool or a built-in plugin, drafts stop with the reason `unsafe`. Check the new version, then extend `plugins` in `line-drafts.ts`.

### Using your own setup

**Whoever controls your linked Telegram account can run commands on this computer.** Only enable this for an account and projects you trust. A shell can reach your files and sign-ins. The listener takes the server's word that a message came from your chat, so whoever runs that Zack server or its bot could do the same. Local hooks, plugins and servers can run code too.

```sh
zack line --agent claude --own-setup
zack line install --agent claude --own-setup --permission-mode plan
zack line --agent codex --allow-broader-permissions --own-setup
```

- Off by default. The switch applies to messages from your current private Telegram link, including its topics. With Claude Code it also applies to schedules you set up for that link. Trust anyone who can edit those prompts. Groups and webhooks never get this access. Messages from the app, older servers without a private chat marker and background chores keep their usual limits. Custom programs cannot use this switch.
- With this switch on, closed Claude Code turns cannot write `CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md` or `AGENTS.override.md` in the work folder or below it. Closed Codex turns get read-only rules for those names, `.claude` and `.mcp.json` at the work folder root. Codex 0.180.0 can still create them in subfolders. Check instructions before trusting a folder, especially if you previously worked there with the switch off.
- Claude Code reads user, project and local settings, including skills, plugins, hooks, MCP servers and CLAUDE.md. Its permissions apply. Override them with `--permission-mode manual` (also called `default`), `acceptEdits`, `plan`, `dontAsk`, `auto` or `bypassPermissions`. The last mode bypasses permission checks. Requests for human approval are refused, unless you start with `--approvals`.
- Codex uses its own configuration, rules and sandbox. Its normal project trust and hook checks still apply. Approvals that need a human are refused. Keep `--allow-broader-permissions` for Codex. In an untrusted folder, Codex defaults to read-only. It cannot write the files needed to send attachments or ask questions with buttons.
- The listener sends generic tool names without arguments or spoken previews. Open Telegram for the reply. The app shows a notice. Wait for delivery before unlinking. Undelivered private replies stay hidden in the app and cannot go to a new link.
- If the server is downgraded while a private reply is waiting, the listener keeps that reply and says so in its log. Later replies go through. It arrives once the server supports private delivery again. A waiting question also holds the later messages of its thread. `/new` or `/stop` drops the question.
- Use the same account and configuration folders as the terminal. The service keeps `PATH`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and, with this switch, `SHELL`. The listener still passes only selected variables. Configure any other programs you need in the agent's own settings.
- To switch back, restart the listener or install the service again without `--own-setup` and `--permission-mode`. The conversation stays, including what the agent has already seen. Use `/new` for a fresh conversation.

### Allow and Deny for tools

```sh
zack line --agent claude --own-setup --approvals
```

With this switch Claude Code asks you in your private Telegram chat before a tool that your settings and its mode neither allow nor refuse. Without it such a call is refused, as before. Off by default. It needs `--own-setup` with Claude Code, and a server and a bot that know it. Groups, schedules, webhooks, chores, drafts, messages from the app and Codex never ask.

- Allow runs that one call, once, exactly as Claude Code asked for it. It adds no rule. Deny, Stop, no answer within 5 minutes and any unknown answer refuse it. Claude Code is told, goes on without it and says so, and one line below the answer says it too.
- A turn shows one call at a time. If nobody answers, the calls that waited behind it are refused as well. The wait counts towards `--minutes` and keeps one of the `--parallel` places. A typed message is not an answer.
- The card names the tool, the folder without its path and the command, file or address, up to 1,000 characters. The masks for steps hide secrets. `partial` says that something is hidden or cut off, `outside` that a file is not in the folder. Links are followed first, so a link that leads out of the folder shows its target. A command keeps other paths as written, with the folder and your home shortened. A line break inside an argument shows as `↵`, a gap of 40 spaces or more as its length. The contents of a file to write are not shown. Names from `.telegram-inbox` can appear, since only the chat that sent them gets the card.
- A waiting call is only in the memory of the listener and the server. It is in no table, log, push or event of the app. It survives a restart of the bot or the server and a lost connection, up to its 5 minutes. When the listener itself ends, Claude Code refuses the call and stops. The message is then tried again with the usual note, and a call gets a new card. The old card can no longer allow anything.
- `AskUserQuestion`, `EnterPlanMode` and `ExitPlanMode` stay off, as without the switch. Another question of the program to its host, such as one from an MCP server, is cancelled at once.

How it works: `line-approvals.ts` starts Claude Code with `--permission-prompt-tool stdio` and streaming input. Claude Code 2.1.358 then sends a `control_request` with `can_use_tool` only for calls that need an answer, and it takes the first `control_response` alone. If its input closes, it refuses the call.

- Both streams ask with `approvals=1` beside `events=1` and check `approvals: 1` in `ready`.
- The listener's `state` carries `approvals: { id, run, tool, text, partial?, outside?, folder, until }[]`, at most one for each run. Such a state may have 64 KiB. The bot gets the same list in its `state`, also after a reconnect. A call that is not in the newest state is over.
- If the connected bot did not ask for them, the reply to `agent/event` has `approvals: false` and the listener refuses the call at once. Without any bot it waits for one.
- The bot answers with `POST event` and `{ kind: "approve", chat, linkId, agent, id, answer }`, `answer` being `allow` or `deny`. The first answer counts and gets `sent: true`, also when it is repeated. Another one gets `sent: false`.

### Listener files and limits

| What | Where, in `packages/cli/src` |
| --- | --- |
| Command, flags, help | `line-command.ts`, `line-text.ts` |
| Stream, confirming, running, sending | `line-listener.ts` |
| Group stream, topic runner and restricted program | `line-groups.ts`, `line-group-runner.ts`, `line-group-claude.ts` |
| Schedules and webhooks | `line-jobs.ts` |
| Drafts of a reply | `line-drafts.ts` |
| Background work, separate from chat | `line-chores.ts` |
| Claude Code, Codex, any program, and their limits | `line-agents.ts` |
| What is kept on disk | `line-state.ts`, in `~/.local/state/zack/line/<profile>` |
| The service | `line-service.ts` |
| Tests, with a stand-in for the server and for `claude` | `line-*.test.ts`, `packages/cli/test` |

- With `--agent claude`, the listener also asks `/api/v1/chores/next` for background work, even if the person has no Telegram connected. Use `--no-chores` to turn it off here. For a service, include the flag at install time. An older Zack that answers 404 is asked again in an hour.
- Chat goes first. Chores run in separate Claude Code processes, one at a time unless the person allows more on the Agents page, so a message can be answered while a chore is running. The server chooses the tier (fast uses Haiku, balanced uses Sonnet, deep uses Opus). The chat model and web server do not apply.
- Each attempt gets an empty temporary folder, up to two turns and no saved conversation. Claude Code uses `StructuredOutput` to return the answer. The listener stops if startup lists any other tool, an MCP server, a skill or a plugin whose source does not end in `@builtin`. Only the answer schema goes in an argument. Instructions, data and any correction arrive on standard input. The listener keeps none of them in its state or log. Managed settings still apply.
- Zack checks the answer and can ask for one correction within the same lease. Losing the lease drops the answer. A listener that shuts down returns the chore immediately. If it disappears without reporting the stop, Zack can give the chore out again when the lease ends.
- A message is written to disk, then confirmed to Zack, then run. The answer is written to disk before it is sent. After a crash each step can be repeated: Zack knows a message by its id and an answer by its `ref`. A run that was cut off starts again with a note to check what is already done.
- Each thread has its own conversation for each built-in program. The previous conversation stays outside threads. Threads start in the same work folder. Each turn gets its own folder for transfers. Other threads can see those folders and overwrite changes to shared files, so read a file again before editing and leave other turn folders alone.
- `--parallel=3` runs up to three threads at once by default. Choose 1 to 8. The oldest waiting thread goes first. Each message that waits for a free place gets one notice. Answers stay in order within a thread. Up to two files can upload at once while other threads send text.
- `/new` resets this thread. `/stop` ends its running answer and drops its waiting messages except `/new`. The Stop button ends just the named run.
- With the updated server, the built-in agents offer `/sessions`, `/name` and `/status`. The listener tracks its own conversations, including ones left by `/new`. If a saved conversation is gone, the next message starts a new one in the same folder. The answer starts with a notice in the person's language. Explicitly opening a missing conversation returns `gone` and leaves the thread unchanged.
- `--projects <folder>` enables `/repo` for immediate subfolders except those starting with a dot. Choose a root whose contents the agent may read and change. This also makes Claude Code sessions started in the terminal in the current folder available to the linked person. Add `--no-own-sessions` to hide those. Both flags work at installation. Codex only uses recorded thread ids and local rollout files. Its names stay with the listener.
- People who share a computer account and project folders can see each other's Claude Code conversations in those folders unless terminal sessions are hidden.
- Choosing a project takes the most recent conversation started there by this listener that another thread is not using. The first row of `/repo` in a project returns to the agent's own folder and this thread's conversation there. Only an explicit open moves a conversation between threads. Changing sessions drops pending questions in both affected threads. Finish or stop queued work first. Wait for outgoing files before switching. `/new` keeps the project unless the folder cannot be used here, including from the web app.
- `projects: 1` in `ready` and the listener's cap `projects` add folders by reference for the bot's private topics. `projects` lists one level below `--projects` or below `parent`, 20 per page, up to 256 folders and 12 levels deep. It leaves out links, names starting with a dot and the names in `skipped` in `line-projects.ts` such as `node_modules`. Replies hold names and random references. Paths stay in `state.json`. A reference lasts as long as its folder exists. A new link clears them all.
- `bind` gives a new topic its folder before the first message. It never picks up an earlier conversation. `project` changes the folder of a topic and keeps its conversation. In the main chat it works like `/repo`. Both can be repeated.
- With `all: true`, `sessions` covers the listener's 256 latest conversations of every folder, plus the terminal sessions of the current one, and names each folder. `open` then restores that folder. A folder that is gone gives the reason `folder` and changes nothing. The conversation goes on in the agent's own folder only on `open` with `own: true` or `project` with the reference of that folder.
- After a move the transcript stays where the conversation began (`origin` in the library). Claude Code 2.1.358 resumed it from another folder by id and by path, worked in the new folder and added to the same file. A second file with that id under the new folder would win over the id, so the listener passes the path. Codex 0.180.0 goes back to the old folder on resume unless it gets `--cd`. Both keep file names of the old folder in their context.
- The server advertises `sessions: 1` at listener startup. Session requests and private replies go only between the live streams. No database or replay. The listener saves choices with its private state. Claude titles are appended to the existing JSONL. History reads visible messages from bounded portions of the file and can omit older messages and very large records.
- Finish project work before a downgrade. The previous listener cannot see project assignments, questions or waiting input. It discards them on its next state write. A listener without project access cannot run a saved project turn.
- The Linux service stops the whole control group. If you run the listener by hand, stop it normally. Killing it with `SIGKILL` can leave programs running. Before sending input to a built-in program the listener saves its process id and, on Linux, its start time when available. A restart waits for that child to exit before retrying the session.
- The built-in listener asks for `threads=1` with files and events and reports `caps: ["threads"]`. A wait notice has ref `<message id>.waiting`. The server marks it `waiting: true` for the bot so it can keep tracking the run.
- Before downgrading the listener or turning off events, finish the threads. Older versions read the main session, queue and unsent answers, then discard the extra fields for threads and other programs. Keep the updated server in place so it skips topic messages on replay to older listeners. Confirming a later message in the main chat can pass those skipped messages for good.
- Telegram and the bot cut a long text. After a message of more than 2,000 characters the listener waits until nothing has come for a second, and makes one question of all that reached Zack within 2 seconds of each other.
- A connection that was good is made anew at once, then with pauses of up to 12 seconds. For its first 25 seconds the server calls no agent offline that has not been back yet (`returnMs` in `packages/core/src/line.ts`). Change both together.
- An answer that does not come from Zack itself (a proxy's 404 during an update) counts as a lost connection. Only Zack's own words end the listener.
- The listener waits up to one second for output after the program exits. Stop also checks descendants of a personal agent. On Linux it ends other process groups left in the same session. Claude Code starts shell commands in their own sessions. A plain `nohup command >/dev/null 2>&1 &` can keep running after the answer. Stopping the systemd service ends it.
- Personal Claude turns disable background tasks, Monitor, ScheduleWakeup and CronCreate. These can keep a turn open after its answer or schedule work that ends with the turn.
- The listener's own sentences to the person are in `packages/i18n/messages/listener.json`, in the person's language.
- The text of a message leaves this folder once it is answered. Claude Code keeps its own conversation in its own files.
- With events enabled, Claude Code advertises `follow_ups`. It can take up to 32 additional message IDs in the same thread, with up to ten files across the whole turn. The bot sees echoed IDs in `runs[].taken`. One answer goes to the original run. Commands, excess input and messages without a replay wait for the next turn. After a restart, the listener retries the interrupted question and its text additions together with a warning. The first addition with files and everything after it wait for separate turns. If the question itself has files, all its additions do. So a missing file cannot cost you the answer to another question. An older listener can still read their separate queued messages.
- Use `--no-follow-ups` to keep separate turns, including at service installation. Codex and custom programs always start a separate turn.
- With streaming input, Claude Code 2.1.358 echoes each user message with `isReplay: true` and its input UUID. Two messages can come back with joined text. During a tool call they can share the first result. At the end they can get another result in the same process. Close standard input on the first result and keep reading until exit.
- In print mode on that version, `/context` and `/usage` return their display in `result` on both plain and streaming input. Neither used a model. A successful `/compact` produced a `compact_boundary` and an empty result. Only `model_usage_since_last_result` showed the tokens and cost of compaction. The ordinary `usage` and `duration_api_ms` were zero. On resume, `total_cost_usd` and `modelUsage` include earlier turns.
- Claude Code 2.1.358 resumed a print session made without `--restricted` under the listener's restrictions and recalled its test word. With the JSONL removed, it exited with code 1 and reported no conversation. A named session wrote `custom-title` rows with `sessionId` and `customTitle`. A later title can be appended without rewriting the conversation.
- Loopback checks with disposable homes showed that Claude Code 2.1.358 loads skills with `--setting-sources user,project,local`. Both `--safe-mode` and `--disable-slash-commands` hide them. With `--permission-prompts none`, a refused shell command appeared in `permission_denials` even when the program returned a normal answer.
- Codex 0.180.0 remembers a named permission profile on resume. Switching away from the listener's `line` profile needs an explicit permission selection. Its noninteractive `exec` rejects requests for human approval. `--ignore-user-config` still lists personal skills unless they are disabled in `skills.config`. Changing settings leaves previous conversation text in both programs.
- By default Claude Code starts from nothing: `--restricted`, no settings files of the member, no hooks, plugins, skills or other MCP servers, and only the tools named in `claudeArgs`. It may use Zack as this agent, read the web, and use files in the selected folder (default `~/zack-line/<profile>`). It has no shell. If it reports another tool at its start, the run is ended. Settings that an administrator manages for the computer still apply. The flags follow the documentation of Claude Code; the tests check that we pass them, not that Claude Code keeps to them.
- The default work folder must be new, empty, or one that this profile's listener had before. Those are noted in `folders.json` beside the state. A link counts as its target. `--exec` takes any folder, because its program has your rights anyway.
- The agent's sign-in is not handed over. Claude Code starts `zack mcp --code --profile <name>`, and that program reads the saved sign-in itself, as after `zack connect`. No file, argument or environment variable of ours holds it; `ZACK_TOKEN` in the environment is refused.
- Codex keeps a shell, and we cannot check its limits from outside. By default we tell it to give that shell no API keys. It needs `--allow-broader-permissions`. Even with user configuration off, Codex 0.180.0 reads global AGENTS.md from its sign-in folder. Keep that file suitable for the listener. The listener disables personal and project skills by path. On resume it passes the sandbox or permission profile and approval policy from the top level of config.toml to replace the previous turn's restrictions.
- Claude Code connects Zack before its first turn and opens a subscription (`subscriptions/listen`), whose answer is a stream that does not end. `zack mcp --code` passes each message on as it comes (`code-bridge.ts`, the author's file, tested in `code-bridge.test.ts`). When it held them back until the end, every start waited 27 seconds. If answers get slow, look at the time until the `init` event first: it is about 0.2 seconds.
- `lineInstruction` in `line-text.ts` holds one ready lookup, the person's open tasks. It saves the agent most of its searches, and keeps it from `mine: true`, which lists the agent's own tasks. It also says when the list is cut at 100, and names the projects of an agent limited to some, so that it answers "none that I can see". After a merge, check that it still runs in `execute`; a test checks only the names of its operations. Claude Code keeps the instruction a conversation began with, so a changed one counts after `/new`.
- With events and a workspace, the listener asks for normal Markdown. Start a new conversation with `/new` to pick up the instruction.
- Only program text carries `format: "md"` to bots with `events=1`. Notices and file captions stay plain. Long replies reopen code fences and keep table rows together.
- The service takes over the proxy variables you have at `zack line install`, but none that holds a password: the install names it and says where to set it. As everywhere in the CLI, Node uses them only with `NODE_USE_ENV_PROXY=1`, which is taken over too.
- When you merge a release, check that `sseFrames` in `relay-command.ts`, `bridgeCommand` in `connect-harnesses.ts`, `linuxServiceEnv` in `runner-service.ts` and the passing on in `code-bridge.ts` are still there.

## File size

A file attached to a page or a task may have 50 MB; the author allows 10. The number is in `packages/core/src/file-limit.ts`. Server, web app, CLI and the Obsidian import read it from there.

| What | Limit |
| --- | --- |
| Files on pages and tasks, also from the CLI and the Obsidian import | 50 MB, `maxFileSize` |
| The check `file_size` in the database | the same number, written out in `migrations-ours/0006_file_size.sql` |
| Recordings to transcribe, because a model provider gets them whole | 10 MB, `maxVoiceSize` |
| The desktop app | still 10 MB for every file, in `apps/desktop/src/wiki` and `voice.rs` |
| JSON sent to an operation, files of an Outline import, one part of the packed state of an Obsidian import | still 10 MB |

- To change the number, change it in `file-limit.ts` and add a migration of ours that sets the check again. `file-limit.test.ts` in `apps/web/src/server` fails until both agree. Texts that people see take the number from the code.
- A release of the author may bring a new place with his 10 MB, or a migration that sets `file_size` again. After a merge search for `10 * 1024 * 1024`, `10 MB` and `10485760`. `schema.ts` keeps his number on purpose: a change there would end up in his migrations.
- Files are in the database, so the database and each dump grow by their full size. A PDF hardly gets smaller in a dump. 770 MB of random files took 36 seconds to dump.
- The server and the database hold a file in memory as a whole, several times over while it is stored or read. So one file over 1 MB moves between them at a time, uploads and downloads together, and the turn ends before the answer is sent (`turns.ts`). Smaller files do not wait. `events.ts` does not read the bytes back.
- The server receives four uploads over 1 MB at a time. More of them wait with their body unread, so nothing is refused and no client has to try again. Four clients that stop in the middle hold up other large uploads until Node ends them after 5 minutes.
- Give the server container 2 GB and the database 1 GB. Measured with these limits: 16 uploads of 50 MB at once, 8 downloads at once, and 8 of each together. The server needed up to 1.4 GB, the database up to 570 MB without its file cache.
- While a file of 50 MB is stored, other writes wait about half a second.
- A browser downloads a PDF and does not show it in the page. Parts of a file (range requests) are served only for audio.
- One transfer may take 5 minutes in the CLI and in the Obsidian tool, and Node ends an upload to the server after the same time. 50 MB need about 1.5 Mbit/s. A proxy in front needs a body limit of at least 51 MB.

## Markdown in comments and task descriptions

The web app uses the page schema in `apps/web/src/markdown/`. Task and idea comments still go through the same operations as Markdown strings. The server keeps the original text for agents. Only display excerpts and push notifications lose formatting.

- Enter sends a comment. In a list, table or code block it continues editing.
- Shift+Enter adds a line. Ctrl+Enter or Cmd+Enter sends from any block.
- Use the selection toolbar or Ctrl+K for links. The plus menu inserts a table or uploads a file. Typing `/table` followed by a space starts a table.
- Only workspace images load automatically. Raw HTML and artifact code stay visible as source.

The reader preserves plain line spacing, including blank lines before lists. Old text has no format flag. Valid Markdown such as a line starting with `- `, a quote, or matching emphasis delimiters can therefore change appearance. Use a fenced code block for a literal log. Clamped previews use text so a table never gets cut in half.

The comment editor, reader and previews share the marked tokenizer rules in `packages/core/src/markdown-text.ts`. Each editor gets its own parser so wiki pages keep their usual Markdown syntax.

- Names such as `__init__` and `__tests__/file.ts` stay literal. Use `**bold**` for one word. `__two words__` also makes text bold.
- Mail addresses in angle brackets keep their brackets. Asterisks between digits stay visible in calculations.
- Backticks with whitespace just inside them stay visible. Underlining a line with dashes or equals signs leaves it as text. Use `# Title` for a heading.
- Paste Markdown to insert a picture. Typing picture syntax leaves the text editable.

### Editing a sent comment

In the web app choose Edit beside your own task or idea comment. Save with the button, Ctrl+Enter or Cmd+Enter. Enter continues the text. Esc or Cancel asks before discarding a changed draft. The edited mark gives the time on hover and to screen readers.

- The signed-in author still needs write access. Only comments created with `comment.add` or `idea.comment.add` qualify. Some status notes have the same kind but a different creation event.
- `comment.edit` and `idea.comment.edit` check both the original text and edit time under the write lock. A conflict keeps the draft and shows the saved text. Choose Edit saved version to work from that text. Your unsaved draft stays below the editor for copying until you save or discard the edit. Both operations stay out of agent catalogs.
- History keeps the previous text under the project's access rules. Undo checks authorship and access again. Search reads the live text. The existing file triggers follow added and removed links.
- Only newly mentioned people who can read the parent receive a mention. A delivered mention stays delivered on undo. Edits never signal agents.
- See `packages/core/src/ops/comment-edit.ts` and `apps/web/src/markdown/useCommentEdit.tsx`. Migration `0010_comment_edits.sql` adds nullable timestamps to both comment tables. The native app has no edit control yet.

## Russian

Russian is ours, the author knows English and German. How it works and how to translate is in [i18n.md](i18n.md#russian), the words are in [i18n-glossary-ru.md](i18n-glossary-ru.md).

- The texts are in `packages/i18n/messages-ru`. The author's `packages/i18n/messages` is never edited for it.
- `packages/i18n/src/translation.ts` and `packages/i18n/scripts/russian.ts` read and check them. The author's files there have a few lines that call these two.
- `languages` in `packages/i18n/src/languages.ts` has `ru`, `catalogueLanguages` stays at two. `Lang` in the desktop app stays at two: `chosen` in `apps/desktop/src/i18n/mod.rs` reads `ru` as English.
- Migration `0029_russian.sql` allows `ru` in the language check of `workspace_settings`. The other tables have no such check.
- A listener of the Telegram line says `ru=1` when it connects. The server tells one that does not, an older one, `en` for a person with Russian.

After a merge from the author:

1. Run `bun run i18n:generate` and `bun run i18n check`. Remove or rename the Russian keys it names.
2. Run `bun run i18n missing ru --since <last merged commit>` and translate what is new or changed. Until then people read English there.
3. Search the diff for code that knows only two languages: `git diff <last merged commit> | grep -nE '^\+.*("de"|en\|de|\["en", "de"\])'`.
4. Look for a new migration of the author that sets the language check of `workspace_settings` again. Add `'ru'` to the check in his file during the merge. His migrations run before ours, so with a workspace on Russian his check would fail and the server would not start. A later migration of ours cannot repair that.
5. Run `packages/i18n/test/russian.test.ts`, `packages/core/test/russian.test.ts` and `packages/core/test/russian-account.test.ts`.

## Merge a release from the author

1. Fetch the author's repository, make a branch from our `main` and merge the release into it. Merge, do not rebase.
2. In a conflict, take the author's version and put our few lines back.
3. Read the diff of the files below line by line before you merge. They run on people's computers, not only on the server, and background workers update themselves from our server.
4. Look through the new SQL in `packages/core/src/db/migrations` for changes to tables that ours reference, and search for new places with a limit of 10 MB ([File size](#file-size)).
5. Run the checks, then open a pull request against our `main`.

| Read closely      | Files                                                                                                                     |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------- |
| Installer         | `apps/web/src/server/cli.server.ts`, `apps/web/src/server/desktop-downloads.server.ts`                                    |
| CLI and updates   | `packages/cli/build.ts`, `packages/cli/src`, above all `local.ts`, `home-fs.ts`, `connect*.ts`, `hook*.ts`                |
| Background worker | `packages/cli/src/managed-runner.ts`, `runner-service.ts`, `executor.ts`, `harness.ts`, `scripts/runner-entrypoint.sh`     |
| Agent texts       | `docs/setup.md`, `docs/setup`, `docs/agents`: agents follow these as instructions                                        |
| Build and supply  | `Dockerfile`, `package.json` files, `bun.lock`, `.github/workflows`                                                       |

## Checks

```sh
bun run typecheck
bun run lint
bun run i18n check
bun run test --maxWorkers=4
bun run build
```

Set `ZACK_TEST_POSTGRES_URL` for the tests, as CONTRIBUTING.md describes. Without it, the tests of our migrations on a real Postgres are skipped.

## The image

After CI passes for a commit on `main`, `.github/workflows/ours-image.yml` publishes the server image as `ghcr.io/biggreendelta/zack:sha-<full commit>`, and as `latest` if that commit is still the newest. The job summary shows the digest; deploy by digest. You can also start the workflow by hand on `main`; it still requires a passed CI run for that commit.

`GET /api/health` reports the first seven characters of the running commit in `data.meta.commit`.
