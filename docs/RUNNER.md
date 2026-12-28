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

The switches are a page with a form, `/runner`. They are no operation, so no agent tool, no command and
no API token reaches them. The server never starts anything. It answers what is ready, and the listener
on the computer decides. The first version starts Claude Code, on macOS and Linux.

## Threats

| Threat | Answer | What remains |
|---|---|---|
| An agent switches it on, or adds a folder | The page takes a browser session and a form token, never a bearer token. `zack runner on` only notes the folder and opens the page. | A program with the person's browser session is the person. |
| An agent gives itself or another agent work | The last assignment and the last move to `todo` have to be by the agent's own person. Others count only if that person allowed work from anyone. Only the app, the browser and a Slack button count as a person: not an API token, not the GitHub connection. | The app keeps its sign-in in a file of the same user. Whoever reads that file can write as the person. It is the same limit as everywhere in Zack. |
| An agent reopens or restarts its own work | Its own move to `todo` starts nothing. The runner never makes that move either. | None known. |
| The text changes after the person said go | A change of title, text, project or audience by anybody else after that holds the issue back until a person moves it to `todo` again. The computer looks once more right before the start. | Comments still arrive. The prompt calls them information. |
| An outsider writes orders into a comment, a mail or Slack | It never starts anything, and the prompt says that words of others are no order. | The person assigns an issue whose own text is poisoned. The client's permissions are the wall then. |
| A stolen server starts programs on the computer | The server names an issue, never a command. The folder has to be in the computer's own file too, by the same full path. Client, arguments and prompt are fixed in the program. | It can feed text to an agent in a folder that is allowed. |
| The repository attacks the runner | The runner's own git calls run without hooks, file monitor or questions. Nothing in the repository configures the runner. | Tests, build scripts and project settings run as they do when the person starts the agent. |
| The agent does more than it should | It starts with the person's own client settings. Edits in its folder, `git add`, `git commit` and Zack are allowed on top. Whatever would ask a person is refused. "Skip all permissions" is never used. | The agent runs as the same user, without a sandbox. |
| Secrets leak into the agent | It gets a short list of environment variables. Keys still need a release each time. | Files of the same user. |
| It never ends | One at a time for the whole computer, whichever profile it came from. A turn that ends without a result starts no other one, and a card asks the person. | A turn has no time limit. It runs until it ends or the person stops it. |
| Two starts for one issue | See below. | None known. |
| A stop that does not stop | Stopping waits for a start that is on its way and forbids it. It ends everything the client started, politely first, then hard, also when the client itself is gone, and says so if something still runs. It finds what carries the mark of the session, and the group of each turn as long as its client or something with the mark is in it. | A process that took the mark off and left its group. macOS does not tell what its own programs carry, so there one of them (`sleep`, `tail`) can stay when all others in its group are gone. |
| Private issues | Only if the person allowed the agent private access when connecting. | None beyond that. |
| The agent closes its own work | On a computer where an agent starts by itself, everything it finishes is handed in, and a person accepts it. | An agent of the same person on another computer finishes as before. |
| Work is lost | A worktree goes only when the issue is handed in and git calls it clean. The branch always stays. | Files that git ignores go with the worktree. |

## What happens

One small file on the computer holds the one issue at work. Each step is in it before it happens.

- **Claim.** `issue.transition` from `todo` to `in_progress` with the revision that was read. Of two
  computers one gets it. After a crash the server says who began it last.
- **Start.** First the worktree, then another look at the issue and all switches. The client begins
  behind a gate and goes on only after its number is on the disk. If the listener dies in between,
  the client ends without having done anything, and a card says so. An issue that has had a client
  never gets a second one, until a person moves it to `todo` again.
- **Listener restarts, agent still runs.** The new listener knows it by number and start time.
- **The agent asks.** Its turn ends. The answer wakes exactly that session, by the same code as every
  other session, but only while the server says that the issue is at work here, in the folder that
  is allowed. Without an answer of the server nobody is woken. Until then the place stays taken, so an open question holds up what comes next.
- **The turn ends without a question and without handing in,** or a switch went off, the issue
  went to another project, or another folder was allowed for it. The client ends and a card tells the person. Nothing starts by itself.
- **Handed in.** The client ends. The result is the card of every finished issue. The branch is
  `zack/z-<number>`.
- **Sent back.** The person writes what is missing and moves the issue to `todo`. A new session reads
  it, on the same branch.
- **Two computers.** An issue that one computer began stays there, because its branch is there.
  Another one takes it once the first is switched off, and the first one hears that it is no longer
  its own.
- **Server not reachable.** What runs goes on, nothing new starts. A sign-in that ended stops all, also with
  `zack disconnect` and `zack connect --switch`.

## Stopping

- One issue: move it out of In progress, or take the assignment away.
- One project, or one computer: `/runner`. Everybody can stop a project there, whoever allowed it.
- From the computer: `zack runner stop`. It stops every profile of the computer, whichever it is called
  from, holds without a network and without a listener, and names each profile whose server does not know
  it yet. Without a network no card tells it. Only the page can switch this computer on again.
