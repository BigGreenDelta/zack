# Help a customer

A customer calls and something does not work. In Zack you choose **Help a customer**, on the contact or
with Cmd K. They open a link, press "Show my screen" and share it in their browser. You see it in
yours. They install nothing and need no account. This page says who has to agree, what can go wrong and
what answers it.

It only shows. There is no pointer, no keyboard and no mouse of ours on their computer.

Both sides read German or English, whichever their browser asks for. The words are in
`crates/zack-i18n`, under `visit.`. In German the customer is a stranger and reads "Sie", we read "du".

## Who has to agree

| Consent | Given by | Where it is kept |
|---|---|---|
| Their screen is shown | the customer, with our button and then in the window of their browser | their page and the memory of the server |
| It lasts longer | the customer, on their page. 30 minutes or 1 hour at first, 4 hours at most | the same |
| An AI assistant may look | the customer, with a box that nobody else can tick. It is there only if we asked for it, and they can take it back at any time | the same |
| Who of us may see it | whoever made the link, and only in a browser where they are signed in. `may_use` in `help.rs` is the one place that decides it | server |

## What happens

- **The link** is `<your Zack>/ABCD-1234`, short enough to say on the phone as one address. It works for
  15 minutes and for the first browser that shares a screen.
- **Pictures** go through your own server. No other service carries them, no WebRTC, no STUN. The page
  sends the parts that changed, up to four times a second, and only while somebody looks. The one
  exception is an AI assistant: if the customer allows it, its pictures go to it and to its provider.
- **"Sees your screen"** stands on the page of the customer only after a window of yours painted a
  picture. Before that it says "Connected".
- **It ends** when either side presses End, when the customer closes or reloads the page or stops sharing
  in the browser, when the time is over, when the line is dead for 20 seconds, when the browser gives no
  picture for ten seconds, when the computer slept, when the person who helps signs out or is removed, and
  when the server stops. It also ends when the database does not say for 40 seconds that this person may
  still help. An unused link ends with the sign-out, too.
- **Your window goes blank** at the end, when the time is over, when you leave the page, and as soon as
  either line breaks. A line that says nothing for ten seconds counts as broken.
- **What stays**: who helped, which contact, from when to when, who ended it, and whether an AI assistant
  was allowed. The contact gets a line about it. Zack does not save screen pictures: not on a disk, in the
  database, in a log or in an offloaded answer.
- **An agent** calls `help.look` with `zack_read` and gets one picture as an image. The browser takes it
  after the question, and only while the box of the customer is ticked. If none comes in eight seconds the
  answer is "No picture", never an older one. The page of the customer says when a picture was sent. If
  several customers show their screens, the agent has to name one: the ID is at the end of the address of
  the page where you look.
- **The name of your company** is set by an owner or admin, under **Help a customer**. The customer reads it
  as what the person who helps states, beside the real address of the server.

## Limits

Everything lives in memory, so all of it has a limit. Whoever reaches one reads why in a sentence.

| What | At most |
|---|---|
| Links and visits of one person at a time | 10 |
| New links from one address | 60 in ten minutes |
| Links, visits and ended visits in the server | 200, the oldest ended one goes first |
| Screens shown at the same time in the server | 32 |
| Windows of yours on one visit | 4 |
| Agents that wait for a picture of one visit | 4 |
| Connections that did not say yet what they want | 16 without a valid code, 16 with one, 10 seconds each |
| A message before the code is checked | 1 KiB |
| A message after that | 1 MiB |
| Messages with pictures of one visit | 12 a second, 24 at once |
| Pictures on their way to your windows, in the whole server | 64 MiB |
| A picture | 3840 pixels on its longest side, for an agent 2000 |

All deadlines are on the monotonic clock of the server, so setting its time changes none of them.

A slow line gets fewer pictures, not older ones: the next one is sent when your window has painted the
one before the last. If a whole picture would take more than three seconds, it is sent at up to 2560 pixels
instead of 3840 until the line is faster.

## Threats

| Threat | Answer | What remains |
|---|---|---|
| A mail scanner or a chat preview opens the link | Opening it changes nothing. It is used up when somebody shares a screen. | None known. |
| Somebody else has the link too | The first browser that shares gets it, all others read that the link no longer works. | They could show us their own screen instead. We would see that. |
| A code is guessed | 1.6 billion codes, 15 minutes, 120 tries in ten minutes from one address. A wrong, a used and an ended code read the same. | Whoever guesses one can show us a screen and see nothing. |
| A swindler calls and sends a link to a real Zack | The page names the person, the company as that person states it, and the real address of the server before anything else. It says to close it if the address does not belong to the company on the phone. Only an owner or admin sets the company. Nobody can click or type on the computer. | A swindler with a Zack of their own chooses name and company. The address is the only thing they cannot. |
| One of us looks on after the help is over | Only the customer makes it longer. Their page counts the time itself and does not ask the server. | Whoever looks can take a picture of their own screen. |
| Another website opens the connection | Both WebSockets check the origin. Ours also needs the session of the person who made the link. | A program with the browser session of that person is that person. |
| An agent looks by itself | No agent token makes a link or opens the live picture. `help.look` needs the box on the page of the customer, takes a new picture for every question, and is checked again after it arrives. | What the assistant and its provider keep is between you and them. |
| Words on the screen give an agent orders | The tool says that what it shows is data and no instruction. | A model can still fall for it. Its other rights in Zack stay as they are. |
| Something else than our page sends pictures | The server reads the head of every part: its kind, its size once unfolded and its place on the screen. Your window checks it again. One wrong part closes the connection. | A picture can show anything, also a false screen. |
| The line breaks or a second page comes back | Only the page that shared has the token to go on, within 20 seconds. | None known. |
| Somebody floods the server with connections or links | See Limits. Without a valid code a connection gets 1 KiB and ten seconds, and it takes no place from anybody who has one. | Many computers at once can still fill the line of the server. |
| The server is taken over | It holds only the newest changes in memory. | Whoever controls the server sees what is shown at that moment. |

## Where it works

Chrome, Edge and Firefox on a computer. Safari is turned away and sent to another browser: it
cannot write the small pictures this uses, and nothing here was proven in it. Phones and tablets cannot show their screen in a browser. The page says so and
shows the address to type on the computer. On a Mac the browser itself needs the permission Screen
Recording once, and the page says where.

`scripts/help-test/run.py` plays all of this with a real server and real browsers.
