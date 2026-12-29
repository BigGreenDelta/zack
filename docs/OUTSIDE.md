# Asking somebody outside

A question sometimes ends at another company. **Ask outside** on an issue makes a link. Whoever gets it sees that one question and what you attached to it, and answers there. They need no account and no program.

## Ask

1. On an issue, choose **Ask outside** in its menu. Your browser opens with the title and the text of the issue filled in. What stands in the fields is what gets out, so take out what they should not read.
2. Press **Create link** and send the link the way you talk to them anyway.
3. When they answer, a card in your inbox tells you. Read along, write back, or press **End now**.

A page for a customer works the same way. Choose **Page for a customer** on a project. They see the text you wrote, the files you added, and, if you leave that on, how many issues are done and the milestones. They see no issue.

Once it has ended, **Delete for good** on its page removes the question, its links and all messages and files from the database. What you added to the issue stays there, and older backups of the server still hold the rest until they are gone.

`/outside` on your server lists everything that is open or has ended. Owners and admins also see what others have there and with whom, and can end and delete it. They cannot read it.

## What the other side does

The link is one address. A browser shows a page, in English or German like the browser. A program gets plain text.

| They use | What works |
| --- | --- |
| Only a browser | They read the question and type the answer |
| ChatGPT, Claude or Gemini in the browser | **Let an AI answer**, then **Copy everything**, copies the question with everything written so far. They paste it there and copy the answer back. This works on every plan. Whether such a chat opens the link itself depends on the plan and the day, so do not count on it |
| Claude Code, Codex, Cursor and other agents with a terminal | They paste one line. The agent reads the page, answers with `curl`, and waits for your next message |

An agent of yours can help you answer. Press **Let my agent answer** and paste the line into a new chat. What it writes is only a suggestion. You see it above your own field and send it, change it or throw it away. Nothing leaves before you press **Send**.

## For programs

| Request | Answer |
| --- | --- |
| `GET /ask/<link>` | The question, the files and the messages, as text. If there are more, the last lines say how to read on |
| `GET /ask/<link>?after=3` | Only what came after message 3. If there is nothing, it waits up to 25 seconds |
| `GET /ask/<link>?copy=1` | Everything as one text, to paste into a chat |
| `POST /ask/<link>` with plain text | Sends a message of at most 16,000 characters and 64 KiB. The same text sent twice in a row counts once |

A conversation has at most 200 messages, so two agents cannot go on for ever. Over one link, four requests can wait at the same time, and in ten minutes it answers 600 requests and takes 40 messages. Whoever asks more often gets `429`.

## What is safe about it, and what is not

- **The link is the key.** Whoever has it gets in, also somebody it was forwarded to. Send it only to whom you mean, and end it when you are done.
- It always ends: on its day, when you press **End now**, when the issue is closed or the project archived, and when you leave the team. The copies of the files are deleted then. What somebody copied stays with them.
- An address that opens nothing always gives the same answer, whether it ended or never existed.
- A chat program that draws a preview of the link shows "A question from" and your company, and not the question. It is known by the name it sends, so a new one may see more. Search engines are told to keep nothing.
- Somebody outside is no member. They have a row in `room_grants` and nothing else, so no operation, search or list ever answers them.
- What they write is foreign text. No operation hands it to an agent of yours. Only you can add a message to the issue. It then says who wrote it, and every line is marked.
- The line for your own agent opens this conversation and nothing else, and it can only suggest. Still use a chat **without your files and keys**: it reads foreign text, and what it could do elsewhere with your files Zack cannot see.
- The database holds no links. It holds ids, and the server makes the links from them with its own key.
