# Issues that start their agent

A person assigns an issue to an agent and moves it to `todo`. On a computer that said yes, the agent
starts by itself in a git worktree of its own, asks in Zack when it needs something, goes on with the
answer and hands in a result card. This page says what can go wrong and what answers it. The idea is
that of [Symphony](https://github.com/openai/symphony). No text or code of it is in here.

## Who can say yes

Nothing starts unless all of these are true at the same moment. Each one is off until somebody acts.

| Consent | Given by | Where it is kept |
|---|---|---|
| This computer may start work | the person the agent belongs to, in the browser | server, on the connection |
| This project may start work | a person of the workspace, in the browser | server, on the project |
| This folder is this project | the same person as the first, on a page that shows the full path | server, for connection and project |
| The same folder, once more | `zack runner on` in that folder | a private file on the computer |
| This issue | a person assigns it and a person moves it to `todo` | the audit trail |

The three switches are a page with a form, `/runner`. They are no operation, so no agent tool, no
command and no API token reaches them. The server never starts anything. It answers what is ready, and
the listener on the computer decides.

## Threats

| Threat | Answer | What remains |
|---|---|---|
| An agent switches it on, or adds a folder | The page takes a browser session and a form token, never a bearer token. `zack runner on` only notes the folder and opens the page. | A program with the person's browser session is the person. |
| An agent gives itself or another agent work | The last assignment and the last move to `todo` have to be by the agent's own person. Others count only if that person allowed work from anyone. Only the app, the browser and a Slack button count as a person: not an API token, not the GitHub connection. | The app keeps its sign-in in a file of the same user. Whoever reads that file can write as the person. It is the same limit as everywhere in Zack. |
| An agent reopens or restarts its own work | Its own move to `todo` starts nothing. The runner never makes that move either. | None known. |
| The text changes after the person said go | A change of title, text, project or audience by anybody else after the move holds the issue back until a person moves it to `todo` again. | Comments still arrive. The prompt calls them information. |
| An outsider writes orders into a comment, a mail or Slack | It never starts anything, and the prompt says that text by others is no instruction. | The person assigns an issue whose own text is poisoned. The client's permissions are the wall then. |
| A stolen server starts programs on the computer | The server names an issue, never a command. The folder has to be in the computer's own file too, by the same full path. Client, arguments and prompt are fixed in the program. | It can feed text to an agent in a folder that is allowed. |
| The repository attacks the runner | The runner's own git calls run without hooks, file monitor, submodules or questions. Nothing in the repository configures the runner. | Tests, build scripts and project settings run as they do when the person starts the agent. |
| The agent does more than it should | It starts with the person's own client settings. Edits in its worktree, `git add`, `git commit` and Zack are allowed on top. Whatever would ask a person is refused. "Skip all permissions" is never used. | The agent runs as the same user. A sandbox is a later piece. |
| Secrets leak into the agent | It gets a short list of environment variables. Keys still need a release each time. | Files of the same user. |
| It never ends | One at a time per computer, 45 minutes for each turn, three turns without a result, twenty starts a day. Then a card asks the person. | Tokens used until then. |
| Two starts for one issue | See below. | None known. |
| A stop that does not stop | Stopping ends the process group and every process that carries the mark of the run, politely first, then hard. | On a Mac, a process that left the group. |
| Private issues | Only if the person allowed the agent private access when connecting. | None beyond that. |
| Work is lost | The runner deletes nothing that is not committed. A worktree goes only when its issue is closed and git calls it clean. The branch always stays. | None known. |

## States of one issue on one computer

`claiming` → `ready` → `working` → `waiting` or `over`. Each step is on the disk before it happens.

- **Claim.** `issue.transition` from `todo` to `in_progress` with the revision that was read, under a
  key made of issue and revision. Of two computers one gets it, the other hears `stale_revision`. After
  a crash the same call returns the first answer.
- **Start.** The client begins behind a gate and goes on only after its number is on the disk. If the
  listener dies in between, the client ends without having done anything.
- **Listener restarts, agent still runs.** The new listener knows it by number and start time, and
  takes it over.
- **Computer restarts.** The same session goes on in the same worktree.
- **The agent asks.** Its turn ends and the place is free. The answer wakes exactly that session, by the
  same code as every other session, once the place is free again.
- **The turn ends without a question and without handing in.** The session is told to go on, at most
  three times in a row. Then a card asks the person whether to try again. Silence means no.
- **Sent back.** The person writes what is missing and moves the issue to `todo`. The same session goes
  on in the same worktree.
- **Two computers.** An issue that one computer took stays there, because its worktree is there. Another
  one takes it only after the first was signed out.
- **Server not reachable.** What runs goes on, nothing new starts. A sign-in that ended stops all.

## Stopping

- One issue: move it out of In progress, or take the assignment away.
- One project, or one computer: `/runner`.
- From the computer: `zack runner stop`. It ends what runs, holds without a network, and only the page
  can switch this computer on again.
