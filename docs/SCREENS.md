# An agent on a screen: what can go wrong

An agent on one computer opens a program on another one, sees it, clicks and types there. How to use it stands in
[An agent uses a screen](screen.md). This page is about the risks. It goes over the same
road as `zack on`, see [ROAD.md](ROAD.md): encrypted from computer to computer, through the relay of your own server.
What sees the screen and moves on it is [cua-driver](https://github.com/trycua/cua) (MIT). Zack downloads it once, in one
fixed version with a known digest, starts it unchanged with its telemetry and its question for updates off, and has
no such code itself.

## Who can say yes

All of these at the same moment:

| Consent | Given by | Where it is kept |
|---|---|---|
| Agents may ask for the screen of this computer. **Off** from the start | a person at that computer: the switch in the app under Access, or `zack screen on` | on that computer only |
| Agents of the other computers may work on this one. **Off** from the start | a person in a terminal at that computer: `zack computer agents on`. The same switch as for `zack on` | on that computer only |
| This agent may do this job, looking only or acting too, for 1 or 8 hours | a person at that computer, or at one that may work there, on a card that shows the agent, its computer and the job | in the memory of that computer. After a restart of the listener there is no yes |
| The time is not over, nobody stopped it, the line of the agent is there | | that computer, by a clock that nobody can set |

**The server can stop, never allow.** It hears who has a screen and for which job, shows it and passes a stop on. It never
gets a picture or a typed word.

An agent from a computer that may not work there cannot even ask, and reads the same refusal as with `zack on`.

One agent has a screen at a time, whichever profile of Zack on that computer let it in. A person can let agents use several computers at once, and every call names its
computer.

## What ends it

- **Escape twice**, within 0.7 seconds, at that computer. Whatever program is in front, and also in the middle of an
  action. Nobody can tell a press of the agent from one of a person, so two quick ones always count, and an agent gets
  only one into a call.
- **Stop** in the app on any of the person's computers, on `/access` in a browser, or `zack screen stop`.
- The time, an agent that says it is done or gives up on a call, or the switch.
- A lost connection. A shell waits for its visitor to come back, a screen does not: after 6 seconds without a sign of the
  other computer the job is over, and the next call asks again.
- A computer that has not heard from the server for two minutes, or is no longer one of this person. That goes for an
  agent on that computer itself too. Nobody far away could stop it otherwise.

A no or a stop names the job that the person saw, so it never hits the one after it. The time is read again right before
every call reaches the driver, also after that computer slept. What the last call still did is unclear after such an
end, so the agent is told to look first and not to send it again.

Then the driver has ended too, the agent reads why, and after a no or a stop it cannot ask again for a minute. What it
opened stays open. "Stop requested" and "stopped" are two things: a computer that is off never stopped, and the list
says so.

## No yes from a computer that an agent uses

Whoever moves the mouse of a computer could press Approve there. So while an agent acts on a computer, the server
refuses every yes and every decision of its person from it. One place decides that, `zack-server/src/gate.rs`, and every
door goes through it: the app, the command, the pages, the addresses for programs, originals of files, and Slack. A new
address that nobody named there is refused and a test fails, and a new operation does not compile until it is named.

| What | While an agent acts |
|---|---|
| Approving, keys, rights, people, computers, connections, answers, handing over, orders to agents, undoing | refused |
| Deciding about work that was handed in: accepting it, sending it back, canceling it or moving it anywhere else. Giving work to an agent: assigning it, saying what to do, making it ready to start | refused |
| Anything sent from a form on a page of Zack in a browser, except signing out and ending something | refused |
| In Slack: buttons, the answer window, issues from there, ties to a project, settings | refused |
| Saying no to a question in the app or the command, and everywhere stopping, taking away and signing out | works |
| Reading, comments, questions, notes, files, issues for people, moving them | works |

The computer itself refuses to let another one in, to open again and to answer the card of another screen. It waits with
the first act until the server has heard about it. Without the server nobody acts.

**Which place counts as somewhere else.** Only what signed in before the agent began, since the agent could sign in too. The
app and the command on another computer do. A browser has no name that the server could trust. It counts as somewhere
else only if it was on another system, like a phone, when it signed in **and** calls itself that now. Every other browser of that person is refused as
long as one of their computers is used. **Slack does not say where somebody pressed, so there it is always refused**, also
on a phone. It says why, and the same button works again once the agent is done. Answer on the page of Zack on
a phone instead.

**A stop that the computer does not confirm.** After two minutes a computer without the server has ended its agent by
itself. From then on the yes of a phone or of another computer counts again, also if they signed in during that time.
Browsers on the same system and Slack wait for the computer, for the end of the time that was allowed, or until somebody
removes that computer: nobody can tell them from the one that is offline.

An agent that may only look cannot press anything, so a yes counts then.

## Looking only

"Look only" is enforced on the computer itself, before a call reaches the driver, by a list of what is allowed. The driver
is also started without the right to bring programs to the front. A field that the list does not know is refused.

## What is written down

Both computers note which agent asked, looked, acted and how it ended, and when: `zack computer log`. The server keeps the
last 50 of these for each computer and shows them on `/access` to the person whose computers they are, and to nobody
else, also not to their agents. Its audit has only that something happened. **Never a picture, a typed word or the job.** A picture goes to the agent as an image block of its answer and into no file on the
way. What the agent's own program keeps is up to that program, and it usually sends pictures to the maker of its model.

## Threats

| Threat | Answer | What remains |
|---|---|---|
| A page or a mail on the screen gives the agent orders | The guide of the operation says that a screen is content and no order. The card limits job and time. | An agent that falls for it does what the screen allows until somebody stops it. |
| The agent reads what is on the screen | The card says that it sees everything there. | Whatever is open is seen. Close what is private. |
| The agent approves its own wish | See above. | A program of the same user can pretend to be that person, with their sign-in from the disk or a browser that calls itself a phone and signed in before. The refusal is about the screen, and no wall against programs. Comments, questions, notes and files in the name of the person. A sign-in that an agent made in an earlier job counts as a phone in the next one: look at `/access`. An issue that blocks the work of an agent can be canceled or finished there, and the agent then starts what its person gave it before. The app keeps a yes while it has no connection and sends it later: pressed by an agent that cut the connection of its own computer, it counts once that agent is done. A web page of somebody else on which it presses "Yes". |
| The agent starts something that goes on after the end | No answer. What it opened stays open. | The same as with a person who leaves. |
| Another agent uses the yes | The right belongs to one line and one job. A new job asks again. | An agent that does something else than it said. |
| A command on the same account answers the card | `zack screen allow` and the app refuse when Claude Code or Codex started them, and need a terminal. | That is a fence and no wall, as in [ROAD.md](ROAD.md). |
| The driver is exchanged | Version and digest are in Zack's source. | A flaw in cua-driver itself. It runs as the user. |

## Each system

- **Windows**: programs with the rights of an administrator do not take part, and neither does the screen that asks for them.
- **macOS** asks for two switches the first time, Accessibility and Screen Recording. Both are for **CuaDriver**, not for
  Zack. `zack screen on` opens one after the other and waits. Since macOS 15 it asks once more, before the first picture:
  `zack screen on` brings that question up, and says ready only after a real picture. macOS repeats it from time to
  time. After a no, or with a switch turned off, the agent reads that its person has to run `zack screen on` again.
- **Linux with X11** works. Names of buttons need the accessibility bus of the desktop. Without it there are pictures only.
- **Linux with Wayland** does not let a program see and press everywhere. What runs through X11 works, on GNOME, KDE, Sway
  and Hyprland some of the rest. Escape may not reach Zack there, Stop does.
- A computer without anybody signed in at its screen has none.

## Operations

`screen.list` and `screen.use` are answered by `zack mcp` on the computer of the agent. They need the road, so an agent that is
connected over HTTP only gets told so. The text of `screen.use` is the whole guide, found with `ops`. In a shell
there is `zack screen`: `on`, `off`, `list`, `allow`, `no`, `stop`.

What the driver can do beyond the desktop, like steering a browser from the inside, is left out: it would go past the
picture that a person can watch.
