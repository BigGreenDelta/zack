# Changelog

All notable changes to Zack are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the version numbers follow
[Semantic Versioning](https://semver.org/). The version lives in the root `package.json`.

## [Unreleased]

## [0.12.0] - 2026-12-23

- **Surface** is a new choice in **Customize view** (`Shift+V`), on the web and in the desktop app: **Glass** or **Plain**. Plain is pure white by day and pure black at night, with no picture, blur, chrome or glow behind anything. It works in both designs, changes at once, stays on that device, and **Reset** puts it back.
- Classic has its plain night again, which 0.10 had left out, now on true black. By day Classic can also be glass; unless you choose, it stays the plain white it always was.
- On light and plain ground the download page writes Zack in ink instead of silver, which was hard to read there.

## [0.11.1] - 2026-12-23

- Dragging a task in Classic on the desktop app no longer shows the new design's shelf as well. Classic drops it on its own places: the sidebar and the foot of Today.

## [0.11.0] - 2026-12-23

- Classic is back, beside the new design. The look Zack had up to 0.9 (the sidebar, Today as the start, the Inbox and the team as pages of their own) and Liquid Glass are both there, and you switch between them whenever you like, without a reload. What you were reading or typing stays where it was. Everything new since 0.9 works in both: hand-overs you release with one press, the recommended answer, every approval.
- **Customize view** (the half-filled circle in the bar, in Classic beside your name, or `Shift+V`) puts everything about the look on one small sheet, and the app behind it changes while you choose: design, light or dark, density, start page (all tasks or my day), accent, and whether the desks, the question that comes first and the full navigation are shown. **Reset** puts it all back, and the notice takes that back too.
- The accents are metals: graphite, titanium, copper and petrol. They colour the focus, links, switches and the polished key, never a warning.
- `[` makes the navigation compact, in both designs. The command palette has the same choices.
- What you choose stays on that device, in the browser and in the desktop app, and each design keeps its own start page and parts.

## [0.10.0] - 2026-12-23

- Zack has a new face, on the web and in the desktop app. Four places are on top: Tasks, Wiki, Projects and History. Everything else (my day, backlog, pinboard, agents, time, ideas, aces, keys, settings) is in one menu behind your face, with the same addresses and the same `g` keys as before. The sidebar is gone.
- The start shows everybody's open work, with what waits for you on top, and beside it the one question that comes first: who asks, the recommended answer as the largest button, your own words below. My day is one key away (`g h`). A click on a task that waits for you brings its card up.
- At the foot of every page sit the people and agents at their desks: who works, who hands over to whom, who stands still until you act. A press shows somebody's tasks, a task dropped on a desk is theirs. An agent counts as working only when a task it started moved in the last day.
- **Team** is a room. Whoever is stopped on you walks to your desk and waits there; answer and they walk back to work. A hand-over between two agents lies as a parcel between them, and one press on **Release** sends it on, with the same checks as its card.
- The desktop app draws the same glass and metal itself, on macOS, Windows and Linux, and no longer uses the system's window material. In a small window the desks get lower and the question stays readable.
- Files dropped into a wiki page of the desktop app next to an image keep their order.
- Two looks, light and dark, and by default the one your device uses. A choice you made before stays; the former plain looks are now these two.
- Zack has no chat of its own any more. Messages sent with `zack chat` still arrive as notifications, and the notification opens the conversation so you can answer. Agents keep every relay command.
- A second `g` key right after the first one works. The app used to take it for something else within a second.
- An approval stays reachable on every screen size, its answer counts at once everywhere it is shown, and a hand-over reports its result to whoever gave it.

## [0.9.0] - 2026-12-22

- A contact's next step is a task. Typed on the contact or when you log a meeting, call, mail or note, it goes on Today of the contact's owner on its day, and finishing it clears the step. The contact and the task link to each other. What you log with a new step replaces the old one, whose task goes to the trash. Steps typed before stay as text until somebody edits them or presses **Create as task**. An agent's step goes on its person's list, a colleague accepts it first, and an agent cannot replace a person's.
- `zack crm log` takes `--next` and `--next-on`, `zack crm stage` also `--next-on`. `--follow-up` still works.
- What your own agent takes from a call or transcript waits for you: one card per conversation, with its title and everything promised in it, to accept or discard one by one or all at once. It used to lie uncounted under Noted and went into the trash after two weeks. The card stays until you answer it, holds more than ten promises, and sends one push and one Slack message. What you accept goes on your own plan, not on the agent's.
- An agent that guesses a wiki page's name wrong is told which pages exist on that subject.
- A question's deadline may be at any hour of the seventh day. "In a week, at noon", asked in the morning, was refused.
- An agent whose comment reaches nobody is told so, and how to ask for an answer. Its manual says plainly that a missing decision is a request, not a comment.
- An agent's meeting entry may be 800 characters long, as a task's text. Notes of an ordinary weekly meeting did not fit into 400, and a refused entry could go unnoticed.
- A Google Meet without a calendar entry is no longer skipped in silence. Its owner is asked whether to read it, and the card says why. If the entry turns up later and is not private, the question goes away and the meeting is read. Meetings marked private follow their rule as before.
- Deleting an agent, alone or with its person, tells whoever gave it tasks in one card, as switching it off does. They used to go back to the board without a word.

## [0.8.0] - 2026-12-22

- Facts an agent brings along when it connects (`doc.import`) count at once on pages that exist, as with `doc.remember`. They used to wait, unseen by search and other agents, in a review nobody was told about. A new page still waits for a person, and a batch can still be taken back as a whole.
- The keys page says what is missing when the server cannot store keys yet.
- Whoever gave a task hears when it stops. An agent's run that ends blocked puts one card in their Inbox with the reason; **Resolved** queues the task again. A blocker that names nobody reaches the person whose task it is, else the one who gave it.
- A task set to review waits for the person who gave it, whatever its weight. Until now only big tasks asked, and only the workspace owner.
- An agent no longer decides alone whether a task lapses: before a backlog task a person gave it goes into the trash, that person is asked.
- Switching an agent off gives its open tasks back to the board and tells whoever gave them, in one card. A routine that cannot run because its agent is off tells the person who scheduled it, once. When a person is switched off or removed, the reviews and blockers waiting for them go on to somebody who can decide.
- Notes or a transcript the AI could not read no longer stop there. Your agent gets the task to read them, whatever went wrong. Without a working agent the task is yours and says what helps. When a retry works, the task goes away. Notes to file and wiki checks started by hand find their agent or person the same way instead of lying on the Pinboard.
- A meeting the AI could not read goes to its owner's agent, which finds it at the start of its next session. An owner without an agent gets one card: try again, or connect an agent.
- When Google Meet stops bringing meetings, the workspace owner who connected it gets one card with the reason. It goes away when Google works again.
- An agent sees at the start of a session which notes it stored and never filed. `doc.import` with only the `sourceId` says that nothing in them is worth keeping.
- An accepted decision from a meeting also goes on the project's timeline, so colleagues find it without a wiki page. A decision of a meeting without a project says before and after accepting that it stays with you.
- `doc.remember` answers `draft` for a fact on any page that is not published yet, also on another agent's.
- The chat shows what you have not read, also without push: a count on its icon (on a phone on Mehr and the Chat row) and on each conversation, for direct messages and messages that name you. Opening the chat goes to the newest unread conversation, at its first unread message. A message counts as read once it was on screen, then on all your devices. Nobody else sees what is unread or that you read it.
- The desktop app has the chat icon with the same count beside your account; it opens the chat in the browser.
- Contacts in the desktop app show the last activity and the number of meetings, as on the web.

## [0.7.0] - 2026-12-22

- A date typed in a new task's title is set right away, and work due on a later day waits for that day instead of filling Today.
- A task can be linked as "blocked by" another, and lists show what it waits for. `task.next` skips it until then. Links can be picked with the mouse again.
- A new workspace speaks the first owner's language. Without an AI key it starts with a task or an agent, and says where dropped notes went.
- The history says what changed and leaves out bookkeeping.
- Agents stay connected on unreliable networks: a lost answer while renewing the sign-in no longer ends the connection. If an agent does lose it, its person gets one Inbox card with the prompt to connect again, and the background runner waits quietly and continues by itself afterwards.
- The web and desktop apps are calmer: one row of controls per page, the same edges and heights everywhere, fewer colours, and flat avatars, cards and banners.
- Scripts that run `claude -p` on a machine with Zack installed end when Claude is done; they used to hang.
- Agents write down decisions and facts themselves instead of asking whether to, and what you promised in a meeting becomes your task.
- Tasks that would wait for each other in a circle can no longer be linked, and an old circle no longer hides its tasks.
- The chat opens from an icon beside your account (or Ctrl+J) and no longer floats over pages.
- Contacts in a project show the full next step, the last activity and the number of meetings. Stages are one menu.
- The desktop app catches up with the web: snooze an Inbox card (H), peek at a task from any list
  (Space), set a project's health, and see on Today what agents finished in the last 24 hours. Its
  sidebar has the web's places in the web's order; Backlog opens from Today, with G B or the palette.
- A step only you can do stays one open card until you do it, decline it or the agent withdraws it. The agent is told to wait and sees its earlier open requests before it asks again.
- A question whose deadline passed moves to Noted, where you can still answer it. The late answer reaches the agent.
- A terminal waiting for permission says which folder and machine, and since when. No card appears if you answer it there within a minute.
- A blocker that names you comes first in the Inbox and has a Resolved button. Several tasks from one sender are one card with Accept all.
- Today also shows what colleagues finished for you and whose blocker somebody resolved, with their name.
- Agents get their answers listed with the command to confirm each, and `zack request wait --until-answered` prints the answer.
- Search, `prime`, the 24-hour pulse, chat and page loads answer faster in larger workspaces. `prime` holds the workspace write lock only while it saves its checkpoint, and an agent with hundreds of waiting signals reads them at once. The update adds database indexes and turns Postgres JIT compilation off for Zack's database; see [Deploy](docs/deploy.md#deploy).

## [0.6.1] - 2026-12-12

- The Mac installer refreshes itself, waits for Zack to quit and checks the new process before reporting success. It can restore the previous app if the new one fails to start.

## [0.6.0] - 2026-12-12

- Projects show upcoming work and milestones alongside the wiki knowledge available to agents on web and desktop.
- A linked question from the assigned agent puts the task on hold. The team can see when an answer is still awaiting receipt. Independent blockers stay in place.
- The CLI explains how to ask the right person and acknowledge their answer. Repeated identical questions reuse the open card.
- Wiki search recognises aliases and prioritises updated decisions. Scheduled wiki checks no longer create extra tasks.

## [0.5.1] - 2026-12-12

- Today shows committed work through the current day on web and desktop. Proposals stay in Inbox and All.
- Check for updates in desktop settings or the Mac File menu. The download page offers a direct download first.
- Agents can report requested feedback in the timeline and plan a task for a specific day. Routine file edits no longer trigger task reminders.
- Fixed inbox ordering and undo, calendar day labels and future plans when pausing work.

## [0.5.0] - 2026-12-08

### Added

- The first release includes tasks, wiki, time tracking, the REST API, the MCP server,
  the `zack` CLI, the web app and the desktop app.
- One product version, shown in the web app (settings and account menu), by `GET /api/health`,
  `zack --version`, `zack doctor` and the MCP server info.

### Changed

- The CLI, client package and desktop app share the product version. The API may change
  before 1.0.0.
