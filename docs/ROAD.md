# Every computer of mine reaches every other one

A person adds their computers once. From then on `ssh web-2.zack` and `zack on web-2 -- <command>` work,
without an open port, an administrator or a third party. This page says what can go wrong and what answers
it. The network is [iroh](https://github.com/n0-computer/iroh). Its relay runs inside `zack-server`, at
`/road/`. On the screen this is called **Computers**.

## Who can say yes

A connection from one computer to another needs all of these at the same moment.

| Consent | Given by | Where it is kept |
|---|---|---|
| This computer is mine | a person at a computer that already is and at the new one, after both screens show the same number | the signature of that computer over the new key, name and system. Every computer checks it, the server only passes it on |
| It may come to the others | the same person, with the same Enter. **Off** unless they press `b` | in what is signed |
| This one may come here | a person at the computer that is to be reached: `zack computer allow <name>` | on that computer only |
| Agents may work here | a person at the computer that is to be reached, with the second yes or `zack computer agents on`. **Off** at first | on that computer only |
| This computer is open | a person at that computer: `zack computer close`, `zack computer open` | on that computer only |
| Neither is removed | the server | server, and every computer keeps the removed keys itself |

**The server can remove, never add.** It can also ask a computer to close, or to let no agents in. It cannot
open one, and no computer signs because a page says so. So the phone lists, closes, removes and sends agents
away, and does not add.

**A shared folder has a yes of its own.** `zack share` needs none of the above, also not on a computer that has
no others. But a stop is one for all: closing a computer or letting no agents in ends its shared folders in the
same step, here or from the page. Opening it again brings none back.

**An agent cannot say yes.** `add`, `open`, `allow` and `agents on` need a terminal, also at the socket of the
listener. Whoever goes to another computer without a terminal, or out of a session of an agent, counts as an
agent. That is a fence and no wall: a program of the same user can make itself a terminal and look like a person,
and Windows does not tell the listener who has one. What really helps: do not allow the computer at all, or give
the agents a user of their own.

## Adding a computer

1. `zack computer add` makes a **code**, which the server gets, and a **key**, which it never gets. The line is
   `curl -fsSL <zack>/<code> | ZACK_KEY=<key> sh`, and Windows has its own. It works once, for 15 minutes, and
   only while the command stays open.
2. The new computer installs Zack and uses the code. It is signed in as the same agent, without any right.
3. It calls the first one over the relay. Both prove by a MAC over both keys that they have the key of the
   line. Then both show six digits made from both keys and a random part of each.
4. The person compares them and presses Enter on both. Only then the first computer signs, and only now the new
   one has the rights of the sign-in that let it in. It gets the keys that the first one knows, and those that
   were removed. With `zack computer add <where>` the person got there with their own `ssh` and sees both
   numbers on the first computer, so one Enter there is enough.
5. All others accept it, because a key that they know and that may come to them has signed it.

## Threats

| Threat | Answer | What remains |
|---|---|---|
| A stolen server adds its own key | A computer opens only to a key with a signature that leads to one it knows. The first ones came to it directly. | The server can hide, delay and turn off. |
| A stolen server changes the install script of a real line | Nothing. That script runs on the new computer. | The new computer is lost. It reaches no other one, unless the person pressed `b`. |
| Somebody else uses the line first | The number is not on the screen of the new computer. Without Enter on both nothing is opened. | A person who does not compare. |
| One computer is broken into and becomes the way to all others | A new one does not come to the others. One that may not do so cannot give it to a further one. | One with `b` reaches all that are open, and can add more. |
| It ends in a root shell | It runs as the user who pasted the line. The number and the list say "as root". | Whoever pastes as root gets root. |
| A removed computer comes back | It is signed out and thrown off the relay. Every computer keeps its key as removed, so an old backup of the server does not bring it back. What it signs from then on counts nowhere. | A computer that was off since then, together with a stolen server that hides the removal. |
| Colleagues reach each other | The list has only the person's own computers, and the relay has one room per person. | None known. |
| The server reads along | Everything is encrypted from one computer to the other. | Who is connected to whom, when, and how much. |
| Somebody fills the relay | Only signed-in computers get in. 1 MiB per message, 30 s for the handshake, four connections each. | A person's own computer can use up the bandwidth. |
| `ssh` asks about a fingerprint, or accepts a false one | It is not checked, because the computer is proven before SSH says a word. The entry covers `*.zack` only. | None known. |
| Somebody copies the files of a computer | They are that computer. The key alone does not come in where the sign-in is another one. | Until you remove it, whoever has the key also reaches the others. |
| Another account on the computer goes along | The local socket answers the same user only. | An administrator. On Windows a listener with administrator rights answers only such programs. |
| The makers of iroh or anybody else learn something | None of their relays, address books or name servers is used, and no UDP port is opened. | None known. |

Both computers note in a file of their own who came or went, and when. Never what was typed.

## Stopping

- "Asked to close" and "closed" are two things, and the list says which one it is. A computer hears it at once,
  ends every visit with everything it started, and then says so. A removed one counts as gone once it was
  turned away at the relay. One that is off or stolen may never look, and the list says that.
- Without news of the server for 30 s nobody new gets in, and after 120 s whoever is there has to go. A
  removal that arrives counts at once. All of this runs on clocks that nobody can set.
- A break of the connection or a restart of the server does not end a shell. It goes on where it was, if the
  way is back within 120 s.
- A program that left its session on purpose (`setsid`, `systemd-run`) goes on, as with every SSH. On Windows
  nothing does.
  `zack agent --on web-2` is stricter: it runs `zack hands` over there, which finds and ends those of `setsid` too.
  It counts as an agent also when a person started it, works 8 hours at most, and `zack hands` runs only in a visit.
- What runs for a visitor stands in `road-here.json`, in the folder of the profile. `zack computer close` and
  `zack computer agents off` wait 3 s for the listener. If it hangs, they write the answer to the disk, end the
  listener and then all that stands there. The app shows from the same file which agents work here.

## If a computer is lost

Remove it on any other one or on the phone. Whatever it added before stays, and every one that is left can add
the next. Its name is free again. **If all are lost, start again: remove them on the page, run `zack computer
add` on a new first one, and give each remaining one a new line.** A computer that was off for 30 days is signed
out and needs a new line too.

## Limits of this version

- All traffic goes through the server. `scp` and `sftp` need the program `sftp-server` over there. `ssh -L`
  reaches only that computer itself. There is no address for a page over there.
- An update of Zack restarts the listener, and that ends open shells. `zack computer update web-2` goes on by
  itself over there. If the new listener is not back at the server within a minute, the old program returns.
- The signed text, the MAC and both protocols carry a 1 in their name, so that a later version can read them.
- After a restart Linux needs lingering, which the join switches on or says why not. Mac and Windows need
  somebody to sign in. On Windows a visit gets PowerShell.
- A proxy is used if `HTTPS_PROXY` names it. The settings of the system are not read.

## Screens

An agent can use the screen of a computer over the same road. It needs `zack computer agents on` there like every other
work of an agent, and a switch and a yes of its own on top. See [SCREENS.md](SCREENS.md).
