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
on the computer decides. It starts Claude Code, Codex or OpenCode, whichever `zack runner on` found or
was told with `--client`, on macOS and Linux.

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
  Another one takes it once the first is switched off or a person gives it away, and the first one
  hears that it is no longer its own.
- **Server not reachable.** What runs goes on, nothing new starts. A sign-in that ended stops all, also with
  `zack disconnect` and `zack connect --switch`.

## Handing over

Changing who works on an issue is the handover. A person picks another agent on an issue that is in
progress, in the app or on the phone, and nothing else. The work goes from any agent on any computer to
any other: Claude Code, Codex and OpenCode, on the same computer or another one.

1. **The old computer hears it.** It ends the client that it started, or writes into the window that a
   person opened, and asks that session for one thing: write the Stand (done, next, what to watch out
   for) and stop. It waits three minutes at most. Meanwhile it says that it is handing over.
2. **Its folder becomes one commit.** All changes, also new files, not what git ignores. It is made
   beside the index, so nothing that is staged moves. The same folder always gives the same commit.
3. **The commit goes to `origin`,** as the branch `zack/z-<number>`, never with force. The Zack server
   never sees a file. It gets the name of the commit.
4. **The issue goes back to `todo`,** in the same step in which the server notes the commit. From here on
   it is an issue that a person gave to the new agent. There is one claim and one start, as above.
5. **The new computer** fetches the branch, makes its worktree at exactly that commit, and starts its
   client. The prompt says that somebody worked on it before, and from when that state is.

The issue says in one line what the new agent started from: with the files of the handover at a certain
time, or from the notes only. An agent that stopped or ended without a result still gives its folder away.
A session inside another program cannot be told. Its folder goes as it is once it is closed. An issue that
is in review carries no files, its commits are on the branch. Codex cannot commit in its worktree, so
Zack commits what it left there.
Slack has no list of agents. Its button opens the page of the issue, and that has one.

### Who can say yes to it

| Step | Who |
|---|---|
| The work goes away from an agent | its own person, or a person whom it takes work from. A colleague's yes on the card counts for a change that this person proposed |
| Files leave a folder | the same person, and the folder has to be the allowed one of this project, on the server and on the computer. Otherwise only the Stand goes over |
| The new agent starts | everything in the table above, for the new computer. Without it the issue waits in `todo` |
| An agent wants it | nobody. Its own change of the assignee stops and starts nothing |
| "It has left" is said | only the computer that holds the running claim, once, for exactly that run. A late one after a takeover changes nothing |

### What can go wrong

| When | What happens |
|---|---|
| The old computer is off or asleep | After 90 seconds without a sign of it the new one takes the issue over with a claim of its own, from the last commit that was handed over. If there is none it has the notes only. The issue and the prompt say which, and from when. |
| It comes back | The server names the issue as gone. Its client ends, an open window is told to stop, and its folder stays as it is. |
| It dies before the push | It begins again after the restart. The Stand is asked for once. |
| It dies between push and handover | The same folder is the same commit, so the push has nothing to do and the handover follows. |
| Both computers want it | The handover and the claim are writes with a revision under one lock. One of them wins. |
| A second pick while the first is under way | The work leaves once, and whoever is picked at that moment gets it. Picked back: a card says that it stopped. |
| Something looks like a key | Names like `.env`, `*.pem` and `id_*`, and text that begins like a known key, stay out of the commit and are named on a card. If such a thing is in a commit already, no file goes over. |
| The branch was moved by somebody else | The push is refused and not repeated. Only the Stand goes over, and the card says so. The new computer never takes a commit that was not handed over. |
| No remote, no network, no right to push, or a repository with submodules or Git LFS | The same: the Stand goes over, and a card says why and in which folder the files still are. |
| The repository on the new computer is hostile | git runs there without hooks, monitor and questions. The branch is content like the issue itself: tests and build scripts run as they do when the person starts the agent. |
| Files are lost | Nothing deletes or resets the old folder. It stays as it was and is used again when the issue comes back. What differs from the commit that comes back is never overwritten: then it does not start, and a card says so. |

## Stopping

- One issue: move it out of In progress, or take the assignment away.
- One project, or one computer: `/runner`. Everybody can stop a project there, whoever allowed it.
- From the computer: `zack runner stop`. It stops every profile of the computer, whichever it is called
  from, holds without a network and without a listener, and names each profile whose server does not know
  it yet. Without a network no card tells it. Only the page can switch this computer on again.
