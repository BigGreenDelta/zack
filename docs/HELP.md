# Help a customer

A customer calls and something does not work. In Zack you choose **Help a customer**, on the contact or
with Cmd K. They open a link, press "Show my screen" and share it in their browser. You see it in
yours. They install nothing and need no account. This page says who has to agree, what can go wrong and
what answers it.

It only shows. There is no pointer, no keyboard and no mouse of ours on their computer.

## Who has to agree

| Consent | Given by | Where it is kept |
|---|---|---|
| Their screen is shown | the customer, with our button and then in the window of their browser | their page and the memory of the server |
| It lasts longer | the customer, on their page. 30 minutes or 1 hour at first, 4 hours at most | the same |
| An AI assistant may look | the customer, with a box that nobody else can tick. It is there only if we asked for it, and they can take it back at any time | the same |
| Who of us may see it | whoever made the link, and only in a browser where they are signed in. `may_use` in `help.rs` is the one place that decides it | server |

## What happens

- **The link** is `<your Zack>/ABCD-1234`, short enough to say on the phone. It works for 15 minutes and
  for the first browser that shares a screen.
- **Pictures** go through your own server and nowhere else. No third party, no WebRTC, no STUN. The page
  sends the parts that changed, up to four times a second, and only while somebody looks.
- **It ends** when either side presses End, when the customer closes or reloads the page or stops sharing
  in the browser, when the time is over, when the line is dead for 20 seconds, when the computer slept,
  when the person who helps signs out, and when the server stops.
- **What stays**: who helped, which contact, from when to when, who ended it, and whether an AI assistant
  was allowed. The contact gets a line about it. No picture is ever written to a disk, the database, a
  log or an offloaded answer.
- **An agent** calls `help.look` with `zack_read` and gets the newest picture as an image. The page of
  the customer says when that happens.

## Threats

| Threat | Answer | What remains |
|---|---|---|
| A mail scanner or a chat preview opens the link | Opening it changes nothing. It is used up when somebody shares a screen. | None known. |
| Somebody else has the link too | The first browser that shares gets it, all others read that the link no longer works. | They could show us their own screen instead. We would see that. |
| A code is guessed | 1.6 billion codes, 15 minutes, 120 tries in ten minutes from one address. A wrong, a used and an ended code read the same. | Whoever guesses one can show us a screen and see nothing. |
| A swindler calls and sends a link to a real Zack | The page names the person, the company and the real address of the server before anything else, and says to close it if nobody asked for help. Nobody can click or type on the computer. | A swindler with a Zack of their own chooses name and company. The address is the only thing they cannot. |
| One of us looks on after the help is over | Only the customer makes it longer. Their page counts the time itself and does not ask the server. | Whoever looks can take a picture of their own screen. |
| Another website opens the connection | Both WebSockets check the origin. Ours also needs the session of the person who made the link. | A program with the browser session of that person is that person. |
| An agent looks by itself | No agent token makes a link or opens the live picture. `help.look` needs the box on the page of the customer, and is checked again after the picture arrives. | What the AI provider keeps is between you and them. |
| Words on the screen give an agent orders | The tool says that what it shows is data and no instruction. | A model can still fall for it. Its other rights in Zack stay as they are. |
| Something else than our page sends pictures | Size of a message, of a picture and its kind are checked, and our page draws nothing larger than a screen. | A picture can show anything, also a false screen. |
| The line breaks or a second page comes back | Only the page that shared has the token to go on, within 20 seconds. | None known. |
| The server is taken over | It holds only the newest changes in memory. | Whoever controls the server sees what is shown at that moment. |

## Where it works

Chrome, Edge and Firefox on a computer. Safari is turned away and sent to another browser: it
cannot write the small pictures this uses, and nothing here was proven in it. Phones and tablets cannot show their screen in a browser. The page says so
and shows the address to type on the computer. On a Mac the browser itself needs the permission Screen
Recording once, and the page says where.

`scripts/help-test/run.py` plays all of this with a real server and real browsers.
