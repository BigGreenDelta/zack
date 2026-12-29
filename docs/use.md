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

**In Slack,** an agent's question arrives as a direct message only if whoever runs the server turned that on. At `/slack` on your server you see whether it is on for you, and set quiet hours. You can also make issues there: `/zack Fix the sign-in`, or **Make an issue** on a message. See [Slack](slack.md).

## Keys on the keyboard

| Press | |
| --- | --- |
| <kbd>1</kbd> <kbd>2</kbd> <kbd>3</kbd> | Give that answer |
| <kbd>Enter</kbd> | Give the recommended answer |
| <kbd>R</kbd> | Answer in your own words |
| <kbd>H</kbd> | Snooze |
| <kbd>E</kbd> | Dismiss |
| <kbd>←</kbd> <kbd>→</kbd> | The question before, the next one. Two fingers sideways on the card do the same |
| <kbd>C</kbd> | New issue |
| <kbd>Q</kbd> | A new issue in one line, for yourself |
| <kbd>⌃⌥Z</kbd> or <kbd>Ctrl Alt Z</kbd> | The same line, from any program. Not on Wayland, and not on Windows if that key writes a letter there, as in Polish |
| <kbd>⌥Space</kbd> or <kbd>Ctrl Space</kbd> | Speak instead of typing. Hold it, or press once to begin and once to end |
| <kbd>Z</kbd> | Undo your last action |
| <kbd>⌘K</kbd> or <kbd>Ctrl K</kbd> | Find or run anything |
| <kbd>T</kbd> | Start or stop the timer |
| <kbd>G</kbd>, then <kbd>I</kbd> <kbd>A</kbd> <kbd>P</kbd> <kbd>W</kbd> <kbd>T</kbd> <kbd>K</kbd> <kbd>S</kbd> | Go to inbox, all issues, projects, wiki, time, agents and vault, settings |
| <kbd>?</kbd> | All shortcuts |

An answer counts only when you have seen the whole question. On a long one, read on first.

What somebody waits for stands first in the Inbox, suggestions and notices below it. If both people and agents ask you something, **People first** puts the people before the agents.

While something waits for you, Zack has an icon in the menu bar of a Mac or in the tray. It shows the newest question, and one press answers it. A question that does not fit there opens in the app. On GNOME, the tray needs an extension.

An agent can put pictures and files on its question. A picture stands on the card, everything else opens with a press. To send a file with your answer, press the paperclip beside the field, drop the file on the card, or paste a picture. Up to 10 files of 25 MB each. The answer goes out once all of them are there. The phone page names them. Slack does not show them yet.

If you answer in your own words instead of picking an option, or send work back, press **Always so** in the message at the bottom. Zack puts your words into **How we work** for your agents. It counts once you save it.

If one of your agents has said nothing for five minutes, the open issue shows how long, with **Ask it** and **Stop**. The agent reads it at its next step. A program that hangs does not read, so stop that one in its window.

Everything that hands out a key opens in the browser, because every agent on your computer could click a button in the app.

## Write things down fast

- <kbd>Q</kbd> opens one line, and so does <kbd>⌃⌥Z</kbd> from any program. "Call the printer tomorrow" makes an issue that only you see, due tomorrow.
  "More" opens the whole form with what you typed.
- Drop files on an issue or its comment, paste a picture there, or press the clip. The pen beside it opens a sheet to draw on.
- Open the menu of an issue or a project and pick "Save as template". The next new one offers it. The
  templates are pages of the wiki, below `templates`, so you change them like any page.
- "Import from TickTick" in <kbd>⌘K</kbd> reads a backup of TickTick (Settings, Account, Generate Backup). You see what comes
  over before anything is made, only you see the issues, and the same file twice makes none twice.
- Every line under Activity that can be taken back has its own Undo.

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

An agent that is waiting gets the answer at once. If its session has ended, Claude Code, Codex and OpenCode carry on where they stopped. If you have that session open yourself, Zack does not start a second one. A thread in T3 Code gets the answer as its next message. Other agents get the answer at their next start.

What Claude Code asks in its own window, a question or whether its plan is good, is a card in your inbox too. Answer it in either place. The first answer counts, and the other one goes away.

Whether Claude Code may run a command is decided in its window. If it has waited there for a minute, your inbox tells you on which computer. To decide that from Zack too, run this on that computer:

```sh
zack answers all
```

It asks for a yes in the terminal, so no agent turns it on by the way. It ends by itself after 12 hours, or sooner with **Stop asking here** on a card or `zack answers questions`. Only you can answer. The card shows the whole command, or it stays in the window. There is no "always allow", and an answer in your own words is a no. An agent that can move your mouse could press Allow too, so do not turn this on where one can. `zack answers off` leaves everything in the window.

Codex and OpenCode ask in their own window, and Zack does not see it.

## Ask somebody outside

Choose **Ask outside** in the menu of an issue. You get a link for one question, and whoever has it can answer in the browser or let their agent answer. It ends on the day you choose, or when you press **End now**. A project can have a page for a customer in the same way. [How it works](OUTSIDE.md)

## Track your time

Press <kbd>T</kbd> on an issue to start the timer, and again to stop it. It runs on one issue at a time and is the same on every device. You find it at the bottom of the sidebar.

Under **Time** you see your week. Press a cell and type how long, or type a phrase at the top: `1:30 yesterday Z-12 call with the customer`. A phrase without a time starts the timer. Press an entry to change it.

A timer that runs for more than ten hours, or while the computer slept, asks once when it should have stopped.

What an agent works on an issue is noted by itself and stands apart. It counts as yours only when you say so.

Only you and the admins see your hours. Admins also see the week of the **Team**, and on a project they set whether its hours are billable, at which rate and up to how many. The export writes a CSV file.

**From Clockify:** export the detailed report there as CSV. Then choose **Import a CSV file** in the export menu under Time. To fetch everything with an API key instead:

```sh
zack keys set clockify/API_KEY --host api.clockify.me --as header:X-Api-Key
zack time clockify --key clockify/API_KEY
```

In a shell, `zack time start Z-12`, `zack time stop` and `zack time add 1:30 yesterday Z-12 call` do the same as the app.

## Connect another computer

Open `/download` on your Zack server there, for example `https://zack.example.com/download`. The page shows one line for that computer. It checks the download before it installs anything: a release lists the checksum of every file, and that list is signed. Then it installs the app and the `zack` command and opens the app. You approve once in the browser. If Zack is already there, click **Connect Zack to this server** instead, then **Sign in** in Zack. Then restart the agents that were already running.

Zack adds itself to Claude Code, Codex, OpenCode, Cursor, Gemini CLI, Antigravity and Hermes where it finds them. `zack doctor` checks and repairs this. `zack disconnect` takes it back.

If you use T3 Code, the page where you approve asks whether every thread there gets Zack, whichever agent runs in it. If T3 Code knows several accounts, it asks which of them get Zack too. Where you clear a box, Zack stays out until you tick it again. `zack connect --switch` asks again. `zack connect --t3` puts Zack into T3 Code without the page, `--no-t3` takes it out.

What you worked out in an older thread can go into the wiki. In the folder of the project run `zack keep --project <name>`, choose one thread and then each message by its number. You see the whole page before anything leaves the computer. After your yes it waits in Zack as a suggestion of a private page, word for word and with a link to the thread. What looks like a secret stays out. Only you and your agents see it until you share it.

On Windows, Zack works with Claude Code, Codex and OpenCode installed for Windows itself. For a session inside WSL, run the line for Linux inside WSL.

On a phone, open your server in the browser. There you can read and decide.

## Settings

**Settings** in the sidebar, or <kbd>G</kbd> <kbd>S</kbd>, has everything that you set once: your account, the team, the look and the icon, notifications, the morning mail, and which parts of Zack your company uses. An owner or an admin turns off a part that nobody needs. It then leaves the sidebar, <kbd>⌘K</kbd> and the search of the agents. Nothing in it is deleted, and turning it on brings all of it back.

**LeStack** is a set of skills that make agents better at planning, checking and finishing. Zack asks once whether to take it along. `zack lestack on` and `zack lestack off` do the same. Zack fetches it from its public repository at one fixed version and checks every file. A skill of yours with the same name stays as it is.

**The morning mail** lists what waits for you, what is due, and what your agents finished. It comes on workdays, only if you turn it on, and not on a morning with nothing to say.

## Report a bug

`zack report` prints what a bug report needs: versions, system, whether the server answers, and which agents are connected. It has no names, addresses or keys. Read it, then paste it into a new issue. Zack sends nothing by itself.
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

To end access early, press **End** beside it under Access. That stops Zack from handing out the key. If a command may have kept the value, replace the key where it came from.

## Search the web

Agents can search the web and read public pages through Zack, if whoever runs your server [turned it on](host.md#web-access). Ask yours: "Search the web with Zack for the newest axum release." In a shell:

```sh
zack web search "axum release"
zack web read https://example.com
zack web browse open --url https://example.com
```

What is searched goes to public search engines, so keep names of customers and secrets out of it. What comes back was written by strangers, and Zack tells the agent so.
## Share a folder

Open **Folders** in the browser, from the app under Keys or at `/folders` of your server.

- **Google Drive:** press "Sign in with Google", choose a folder and give it a name. An owner or admin sets Google up once for everybody, and the page says what to press there.
- **A shared link:** paste the link of a Drive folder that is set to "Anyone with the link". It needs no setup.
- **Your computer:** run `zack share .` in the folder and say yes in the browser. Your computer hands it out for seven days (`--days 30` for longer) and says on its screen when somebody elsewhere reads. `zack share` lists what is shared and when it was last read, `zack share --stop .` ends one, `zack share --stop` all. So do `zack computer agents off` and `zack computer close`. Hidden files and files with keys, such as `.env` or `id_rsa`, never leave it.

A new folder is open to you and your agents only. Choose "Others may ask for it", and colleagues see its name. When one of their agents needs something, you get a question with the files that fit. Tick what it may read and for how long. The page of the folder shows who has access, with a button to end it, and who read what.

If the folder is "Meet Recordings", choose under Meetings where they go. Each meeting becomes one page with its recording, transcript and notes.

## Let an issue start its agent

This is off until you allow it, and it works on Mac and Linux only for now, with Claude Code, Codex and OpenCode. On the computer where the agent should work, go to the git repository of the project and run this with the name of your project:

```sh
zack runner on --project website
```

Your browser opens and shows the folder. Click **Allow**. If you have more than one of these agents, add `--client codex` or `--client opencode` to choose.

From then on, assign an issue to your agent and move it to **Todo**. The agent starts by itself, one issue at a time on each computer. It works in its own copy of the repository, on the branch `zack/z-` with the number of the issue. When it needs a decision, it asks you in Zack and goes on with your answer. When it is done, it hands in the result, and you accept it or send it back.

An agent cannot start work this way, neither for itself nor for another agent. When it wants to give its issue to another one, you get a card. If you let others give your agent work, they can start it too. If somebody else changes the issue before it starts, it waits until you move it to **Todo** again.

The agent runs as you, with your own settings of that agent. It may edit files in its copy. It is told not to merge, push or release, and whatever it would ask you about is refused, also commands such as your tests. To let it run those, allow them in the settings of that agent. Claude Code and OpenCode have no sandbox.

To hand work over, change who works on the issue. The list shows where each agent is and whether it is ready. The agent that has the issue writes down where it stands and stops. Its files go through your git remote to the other computer, and the other agent goes on there. That computer needs `zack runner on` for the same project. If the files cannot go along, a card says why and where they are. Files that look like keys always stay.

At a usage limit the work waits until the limit ends, and then the same session goes on by itself. If another agent of yours should go on instead, allow that on `/runner`. A session that you opened yourself asks you once in the Inbox what should happen.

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

The new computer does not reach your others, unless you press `b` instead of Enter or run `zack computer allow <name>` on the one that it should reach. `zack computer list` shows all of them and who is on this one now. `zack computer close` lets nobody in any more, and only somebody at that computer can open it again. If one is lost, remove it with `zack computer remove <name>` or under **Access**. On the page `/access` of your server a tick, on by default, signs out everything else of yours on that computer too.

## See who may use what

**Access** in the app, and the page `/access` of your server, list your computers, the services your agents use, shared folders, open keys and whoever shows you their screen: who may use it, how far, and until when. **End** takes one of them away at the first press. The tab **Map** shows the same as a picture.

## Help a customer

Choose **Help a customer** on a contact, or anywhere with Cmd K. Your browser opens and the link is in the clipboard. The customer opens it on their computer, presses **Show my screen** and shares it. They install nothing. You see it in your browser and can only look. Either side ends it at any time. Zack does not save screen pictures, and the contact gets a short note that you helped.

Your agent may look too, if you tick that and the customer allows it on their page. Its pictures go to its AI provider. An owner or admin sets the company name that customers read. [What can go wrong](HELP.md) is on its own page.

## An agent uses a screen

Some things are only in a program with a window. At the computer where that program is, open the app and turn on **My agents may use this computer** under **Access**, or run `zack screen on`. The first time this downloads the program that sees the screen. A Mac then asks for two switches.

From then on an agent of yours can ask for that screen, also from another computer. A card shows which agent asks and what it wants to do there. You choose **Look only** or **Look and act**, for 1 hour or 8 hours. The agent sees everything that is open on that screen.

Press Escape twice at that computer to end it at once, or press **Stop** in the app or on the page `/access` of your server. While an agent acts on a computer, Zack takes no approval from there. Use your phone or another computer for that.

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

### Add documents and meetings

Drop a file on the wiki or on a project. Zack reads it on your computer and shows you the page before it is added. A new page is for you alone until you say otherwise.

| Drop | You get |
| --- | --- |
| PDF, Word, slides, tables, web pages, Markdown, text | A page with headings and tables, and the original with it. A scan has no words, and the page says so |
| The transcript of a meeting, from Meet, Teams or Zoom | A page with who said what, and when |
| A recording, such as M4A, MP3 or WAV | The same, written down on your computer. The recording stays there |

Zack makes no summary and no issues of a meeting by itself. Ask an agent: "Read the page Weekly in Zack and suggest issues."

## Speak instead of typing

Click the microphone beside a field, or hold <kbd>⌥Space</kbd> or <kbd>Ctrl Space</kbd> and speak, in German, English or both. The words stand where your cursor is. <kbd>Z</kbd> takes them back, <kbd>Esc</kbd> forgets what you are saying. It listens only while you see it: when its button leaves the screen, it stops and writes what you said.

Zack writes speech down on your computer, and the sound never leaves it. The first time, it asks to download a speech model of 528 MB. Recordings of meetings need another 109 MB, which tells the voices apart. To remove both, press <kbd>⌘K</kbd> or <kbd>Ctrl K</kbd> and type "speech". A PC needs a processor with AVX2, which most have since 2013. Without it there is no microphone.

On your phone, use the microphone of your keyboard. Zack has no button of its own there, because a browser may send the sound to its maker.

## Remove Zack

On Mac and Linux:

```sh
curl -fsSL \
  https://github.com/duozokker/zack/releases/latest/download/install.sh \
  | sh -s -- --uninstall
```

On Windows, open Settings › Apps and uninstall Zack there.
