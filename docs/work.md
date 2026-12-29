# Let agents work on issues

You give an issue to an agent, and it starts by itself. It asks you in Zack when it needs a decision and hands in the result. This is off until you allow it. It works on Mac and Linux, with Claude Code, Codex and OpenCode.

## Start

1. On the computer where the agent should work, go to the git repository of the project and run this with the name of your project:

   ```sh
   zack runner on --project website
   ```

2. Your browser opens and shows the folder. Click **Allow**. If you have more than one of these agents, choose with `--client codex` or `--client opencode`.
3. Assign an issue to your agent and move it to **Todo**.

The agent works in its own copy of the repository, on the branch `zack/z-` with the number of the issue. Each computer does one issue at a time. When the agent is done, you accept the result or send it back.

The agent runs as you, with your own settings for it. It may change files in its copy. It is told not to merge, push or release. Whatever it would ask you about is refused, also commands such as your tests. To let it run those, allow them in the settings of that agent. Claude Code and OpenCode have no sandbox.

## Give work to another agent

Change who works on the issue. The list shows where each agent is and whether it is ready.

The agent that has the issue writes down where it stands and stops. Its files go through your git remote to the other computer, and the next agent goes on there. The Zack server never gets the files. That computer needs `zack runner on` for the same project.

Files that look like keys stay behind. If something cannot go along, a card says what, why, and where it is.

What was said and done on this issue goes along too, through the Zack server. Known kinds of keys are taken out on the old computer. If the work goes to another person, you are asked first whether they may read it, and until then they get only the files and the notes. Zack deletes the conversation 30 days after the issue is closed.

## At a usage limit

The work waits until the limit ends, and then the same session goes on. This happens twice at most, then a card asks you. If another agent of yours should take over instead of waiting, allow that on `/runner` on your server.

A session that you opened yourself asks you once in the Inbox: go on when the limit ends, give the work to another agent, or leave it.

## Who can start it

Only a person can. An agent cannot start work for itself or for another agent. When it wants to give its issue away, you get a card. If you let others give your agent work, they can start it too. If somebody else changes the issue before it starts, it waits until you move it to **Todo** again.

## Stop

- One issue: move it out of **In progress**, or take the assignment away.
- Everything on this computer: `zack runner stop`.
- A project or a computer, from anywhere: `/runner` on your server. A computer without a network stops when it is online again.

[What can go wrong, and what answers it](RUNNER.md)
