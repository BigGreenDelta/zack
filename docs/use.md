# Use Zack

The number on the Inbox is how many things wait for you. Nothing else raises it.

| What can wait | What your answer does |
| --- | --- |
| A question | The agent carries on with what you chose |
| A key | The agent may use it for a limited time |
| A handoff | The work goes to another agent, with the keys it needs |
| An approval | The work that an agent handed in is done |

## How you hear about a question

**On your computer,** the app shows a notification while its window is not in front, and plays a sound. The number on its icon is how many things wait for you. On Linux, that needs a dock that shows numbers. On Windows and Linux, the app has to be open for this. On a Mac, closing the window is fine.

**On your phone,** open `/notifications` on your server in the browser and tap **Turn on**. This needs a server with a domain. On an iPhone, first add Zack to the Home Screen and open it from there.

**In Slack,** an agent's question arrives as a direct message only if whoever runs the server turned that on. At `/slack` on your server you see whether it is on for you, and set quiet hours.

## Keys on the keyboard

| Press | |
| --- | --- |
| <kbd>1</kbd> <kbd>2</kbd> <kbd>3</kbd> | Give that answer |
| <kbd>Enter</kbd> | Give the recommended answer |
| <kbd>R</kbd> | Answer in your own words |
| <kbd>H</kbd> | Snooze |
| <kbd>E</kbd> | Dismiss |
| <kbd>C</kbd> | New issue |
| <kbd>⌃⌥Z</kbd> or <kbd>Ctrl Alt Z</kbd> | New issue, from any program. Not on Wayland, and not on Windows if that key writes a letter there, as in Polish |
| <kbd>Z</kbd> | Undo your last action |
| <kbd>⌘K</kbd> or <kbd>Ctrl K</kbd> | Find or run anything |
| <kbd>G</kbd>, then <kbd>I</kbd> <kbd>A</kbd> <kbd>P</kbd> <kbd>W</kbd> <kbd>K</kbd> | Go to inbox, all issues, projects, wiki, agents and vault |
| <kbd>?</kbd> | All shortcuts |

An answer counts only when you have seen the whole question. On a long one, read on first.

Everything that hands out a key opens in the browser, because every agent on your computer could click a button in the app.

## Ask an agent to ask you

Every connected agent is told at the start of a session to send you a question in Zack when you have to decide. An agent can still ask in its own window. To be sure, add this line to your `CLAUDE.md` or `AGENTS.md`:

```text
Questions for me go to Zack.
```

To try it, tell an agent:

```text
Ask me in Zack whether duplicate contacts should be merged or skipped, and wait for my answer.
```

An agent can also ask a colleague: "Ask Ben in Zack whether we can deploy today."

An agent that is waiting gets the answer at once. If its session has ended, Claude Code, Codex and OpenCode carry on where they stopped. If you have that session open yourself, Zack does not start a second one. Other agents get the answer at their next start.

Permission prompts are not questions in Zack. If Claude Code has waited in its own window for a minute, your inbox tells you on which computer. You can only decide it there. Zack does not see the prompts of other agents.

## Connect another computer

Open `/download` on your Zack server there, for example `https://zack.example.com/download`. The page shows one line for that computer. It checks the download before it installs anything: a release lists the checksum of every file, and that list is signed. Then it installs the app and the `zack` command and opens the app. You approve once in the browser. If Zack is already there, click **Connect Zack to this server** instead, then **Sign in** in Zack. Then restart the agents that were already running.

Zack adds itself to Claude Code, Codex, OpenCode, Cursor, Gemini CLI, Antigravity and Hermes where it finds them. `zack doctor` checks and repairs this. `zack disconnect` takes it back.

On Windows, Zack works with Claude Code, Codex and OpenCode installed for Windows itself. For a session inside WSL, run the line for Linux inside WSL.

On a phone, open your server in the browser. There you can read and decide.

## An agent that comes with Zack

`zack agent` opens one in the terminal, in the folder you are in. The first time it downloads itself (about 60 MB) and says how to sign in: type `/login` and choose who does the thinking, for example OpenAI with your ChatGPT plan. That sign-in stays on this computer and never goes to your Zack server. The agent reads the skills in `~/.agents/skills` and can look things up in Zack and write there.

It is [Pi](https://github.com/earendil-works/pi), unchanged, with Zack's name and its own folder. A Pi that you installed yourself stays as it is.

With `zack agent --on web-2` it works on another one of [your computers](#your-computers-reach-each-other). The agent, its sign-in and its skills stay here. Only its commands and files are over there. It begins without your earlier talk and without Zack, and keeps nothing. A person has to allow agents on that computer first: `zack computer agents on` over there. It may work there for one hour, or up to eight with `--hours 8`. With `--look` it reads there and changes nothing. When you leave, everything that it started over there stops, and Zack says so. While it works, the app over there says so with a **Stop** button, and `zack computer list` over there says it too. Stop or `zack computer agents off` ends it at once and lets no agent in any more. `zack computer close` lets nobody in any more.

## Give agents a key

1. Open **Keys** in the browser, at `/keys` on your server, and make a collection, which is a group of keys. Tick who may ask for its keys and who may release them. At first only you may release them.
2. Add the key there. Its value never goes through a chat. If it is for a web API, open **Where may it be used** and enter the one host it is for, like `api.stripe.com`.
3. Tell the agent the name. It asks for the key, for 15 minutes, 30 minutes, 1, 8 or 24 hours, on one computer. You see that time and approve or reject.

With a host, the agent does not get the value, unless it asks to see it and you approve that. It tells Zack what to call:

```sh
zack keys call payments/STRIPE_KEY POST /v1/refunds -d charge=ch_1
```

Zack adds the key, makes the call from the server, only over HTTPS and only to that host, and gives the agent the answer without the key in it. The agent can still do at that host whatever the key allows, until its time is over.

This does not cover a command that needs the value itself, like a deploy tool. Leave the host empty for such a key. Then the agent runs the command with it:

```sh
zack keys run mail/MAIL_API_KEY -- ./send
```

The command gets the real value in its environment, and Zack removes the value from what the command prints. The command itself can still misuse it or send it somewhere. Store keys that can do only what the agent needs.

To end access early, choose **Revoke** under Agents & Vault. That stops Zack from handing out the key. If a command may have kept the value, replace the key where it came from.

## Let an issue start its agent

This is off until you allow it, and it works with Claude Code on Mac and Linux only for now. On the computer where the agent should work, go to the git repository of the project and run this with the name of your project:

```sh
zack runner on --project website
```

Your browser opens and shows the folder. Click **Allow**.

From then on, assign an issue to your agent and move it to **Todo**. The agent starts by itself, one issue at a time on each computer. It works in its own copy of the repository, on the branch `zack/z-` with the number of the issue. When it needs a decision, it asks you in Zack and goes on with your answer. When it is done, it hands in the result, and you accept it or send it back.

An agent cannot start work this way, neither for itself nor for another agent. If you let others give your agent work, they can start it too. If somebody else changes the issue before it starts, it waits until you move it to **Todo** again.

The agent runs as you, with your own Claude Code settings and without a sandbox. It may edit files in its copy and commit there. It is told not to merge, push or release, and whatever Claude Code would ask you about is refused.

To stop one issue, move it out of **In progress** or take the assignment away. To stop everything on a computer, run `zack runner stop` there. To allow or stop a project or a computer, open `/runner` on your server. A computer without a network stops when it is online again.

## Your computers reach each other

On a computer that is connected to Zack, open a terminal and run:

```sh
zack computer add
```

Paste the line that it prints into a terminal on the other computer. Both show the same number. If it is the same, press Enter on both. The new one also asks whether your agents may work there. To change that later, run `zack computer agents on` or `off` on that computer. From then on this works, wherever the two are:

```sh
ssh web-2.zack
```

Your agents use the same way with `zack on web-2 -- <command>`. Nothing has to be opened in a router or firewall: everything goes through your Zack server, which cannot read it.

The new computer does not reach your others, unless you press `b` instead of Enter or run `zack computer allow <name>` on the one that it should reach. `zack computer list` shows all of them and who is on this one now. `zack computer close` lets nobody in any more, and only somebody at that computer can open it again. If one is lost, remove it with `zack computer remove <name>` or on the page `/computers` of your server.

## An agent uses a screen

Some things are only in a program with a window. At the computer where that program is, open the app and turn on **My agents may use this computer** under **Agents & Vault**, or run `zack screen on`. The first time this downloads the program that sees the screen. A Mac then asks for two switches.

From then on an agent of yours can ask for that screen, also from another computer. A card shows which agent asks and what it wants to do there. You choose **Look only** or **Look and act**, for 1 hour or 8 hours. The agent sees everything that is open on that screen.

Press Escape twice at that computer to end it at once, or press **Stop** in the app or on the page `/computers` of your server. While an agent acts on a computer, Zack takes no approval from there. Use your phone or another computer for that.

[SCREENS.md](SCREENS.md) says what can go wrong and what is missing on which system.

## The wiki

What you know is in the wiki, and agents search it too. Every fact says where it came from. When a newer fact replaces it, the old one stays in the timeline.

<p>
<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="media/wiki-phone-dark.webp">
  <source media="(max-width: 600px)" srcset="media/wiki-phone-light.webp">
  <source media="(prefers-color-scheme: dark)" srcset="media/wiki-dark.webp">
  <img src="media/wiki-light.webp" alt="The wiki page Refund policy. Below its text stand two facts with their sources: 14 days, full refund, by Jonas on December 21, and the older 30 days from a meeting on December 1, struck through as superseded." width="100%">
</picture>
</p>

A new page by an agent, or its change to a published page, arrives as a suggestion that you accept or decline.

## Remove Zack

On Mac and Linux:

```sh
curl -fsSL \
  https://github.com/duozokker/zack/releases/latest/download/install.sh \
  | sh -s -- --uninstall
```

On Windows, open Settings › Apps and uninstall Zack there.
