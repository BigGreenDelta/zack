# Every computer of mine reaches every other one

A person connects their computers once. From then on `ssh web-2.zack`, `zack on web-2 -- <command>` and
`zack computer open web-2:3000` work from each of them, without an open port, an administrator or a third
party. This page says what can go wrong and what answers it. The network is [iroh](https://github.com/n0-computer/iroh).
Its relay runs inside `zack-server`, at `/road/`. On the screen this is called **Computers**.

## Who can say yes

A road from one computer to another needs all of these at the same moment.

| Consent | Given by | Where it is kept |
|---|---|---|
| This computer is mine | a computer that already is, with its signature over the new key and name | every computer checks it, the server only passes it on |
| Others may work on it | the person, in the browser (`/computers`). A new computer starts with it on, unless the line was made with `--closed`. The computer the first line is made on starts with it **off** | server, on the computer |
| Both belong to the same person, and neither is removed | the server | server. One question, `machines::may_go`, which `passes` answers later |

An agent may make a line, as it may use an SSH it already has. The person gets a card that names the new
computer. Switching on is only on the page. Switching off and removing work everywhere.

## Adding a computer

1. `zack computer add`, or **Add a computer** in the app, makes two secrets: a **code** that the server gets
   as a digest, and a **key** that it never gets. The line is `curl -fsSL <zack>/<code> | sh -s <key>`. It
   works once, for 15 minutes, and only while the computer that made it is on.
2. The new computer installs Zack and shows the server the code. It becomes one more installation of the same
   agent with the same rights, never more. No other computer opens to it yet.
3. It calls the first computer over the relay. Each one proves that it has the key, by a MAC over both
   endpoint keys, so somebody in the middle has nothing to pass on. The first one signs key, name, system
   and person of the new one, and hands it the keys that it trusts itself.
4. Every other computer accepts the new one because a key it already knows has signed it.

## Threats

| Threat | Answer | What remains |
|---|---|---|
| A stolen server adds its own key and gets a shell everywhere | A computer opens only to a key that is signed by one it knows. The first ones came to it directly, not from the server. | During the 15 minutes of a real line the server's own install script sees the key. It can turn off, hide or delay, and say that a computer that was switched off is on. |
| The line is seen by others | Once, 15 minutes, only while the first computer is on. The card and the list name who used it. | Whoever is faster within these minutes is in until removed. |
| An agent goes further than its person meant | "Others may work on it" is closed or open for everybody, also for the person. On one user account nobody can tell the person from their agent, so Zack does not pretend to. | An agent that may work on a computer can do there what its user can. |
| One computer is broken into and becomes the way to all others | The computer the person sits at stays closed until they open it. Each one can be closed. | It reaches all that are open. |
| It ends in a root shell | It runs as the user who pasted the line. The list says "runs as root". | Whoever pastes as root gets root. |
| A removed computer keeps its road | Its sign-in ends and the relay throws it out in the same moment. The others close what it has open there. Without a fresh list for 30 s a computer ends what others do on it. | See "Stopping". |
| Colleagues reach each other | The list has only the person's own computers, and the relay has one room per person: a packet for somebody else's computer has no way. | None known. |
| The server reads along | Everything between two computers is encrypted from one to the other. The relay sees keys, sizes and times. | Who works where and when. |
| Somebody fills the relay | Only signed-in computers get in. 1 MiB per message, 30 s for the handshake, four connections per computer. | A person's own computer can use up the bandwidth. |
| An SSH client is asked about a fingerprint, or a false one is accepted | The fingerprint is not checked, because the road has proven the computer before SSH says a word. The entry covers `*.zack` only. | None known. |
| Another account on the computer uses the road | The local line answers the same user only, as for every other command. | An administrator. |
| Somebody else's server learns something | No relay, address book or name server of iroh's makers is used. Names are looked up by the system. No UDP port is opened. | None known. |
| The server swaps names | The name is part of what is signed. It cannot be changed later. | None known. |

Both computers note in a file of their own who opened what, from when to when. Never what was typed.

## Stopping

"Asked to stop" and "stopped" are two things, and the list says which one it is.

- **Closed or removed in the list:** asked. Every computer hears it at once and ends what is no longer
  allowed, with everything it started. Then it reports who is still on it.
- **Stopped:** the computer itself reported it. A removed one no longer has a sign-in, so it signs this with
  its own key. One that is off or stolen never reports. Then the list says so, and not "stopped".
- While somebody is on a computer it asks for the list every 10 s. Without an answer for 30 s it ends
  what others do on it. A server that restarts faster than that ends nothing.
- A program that left its session on purpose (`nohup`, `systemd-run`) goes on, as with every SSH.

## Where the relay runs

Inside the one server, because that is one thing less to set up. The same program also runs it alone, as
`zack-server relay`, without the database and without the vault key. It then knows nothing by itself: it asks
the main server, with a secret that only the two share, who may connect and into which room, and names who is
connected every 10 s. Who may no longer be there is thrown out. If the main server does not answer for 30 s,
nobody new gets in and those inside end their work by the rule above. A relay that is broken into can hide or
delay computers, like the server, and can read nothing.

Whether a computer is on is what the relay sees. It is kept in memory, and no operation, workspace lock or
receipt is written for it.

## What this version cannot do

- All traffic goes through the server. Direct roads, files (`sftp`, new `scp`) and the map come next.
- An update of Zack restarts the listener, and that ends open shells.
- Linux after a restart: `loginctl enable-linger`. Mac and Windows: once the person has signed in.

## Open: adding from the phone

The wish is that any computer that is on signs a new one, so that a person can add one from the phone. Any
connected computer can make a line and sign, none is the main one. But a phone page comes from the server, so
a computer cannot tell the person's press from a stolen server's. Signing on its word would take away the
first row of the table above. The proposal: the phone gets a passkey that a computer has signed once. Then the phone itself
signs new computers, and none has to be on. Until that is decided, the page on the phone lists, closes and removes.
