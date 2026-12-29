# Asking somebody outside

A question sometimes ends at another company. **Ask outside** on an issue makes a link. Whoever gets it sees that one question and what you attached to it, and answers there. They need no account and no program.

## Ask

1. On an issue, choose **Ask outside** in its menu. Your browser opens with the title and the text of the issue filled in. What stands in the fields is what gets out, so take out what they should not read.
2. Press **Create link** and send the link the way you talk to them anyway.
3. When they answer, a card in your inbox tells you. Read along, write back, or press **End now**.

A page for a customer works the same way. Choose **Page for a customer** on a project. They see the text you wrote, the files you added, and, if you leave that on, how many issues are done and the milestones. They see no issue.

`/outside` on your server lists everything that is open. Owners and admins also see what others have open and with whom, and can end it. They cannot read it.

## What the other side does

The link is one address. A browser shows a page, in English or German like the browser. A program gets plain text.

| They use | What works |
| --- | --- |
| Only a browser | They read the question and type the answer |
| ChatGPT, Claude or Gemini in the browser | **Let an AI answer** copies the question with everything written so far. They paste it there and copy the answer back. This works on every plan. Whether such a chat opens the link itself depends on the plan and the day, so do not count on it |
| Claude Code, Codex, Cursor and other agents with a terminal | They paste one line. The agent reads the page, answers with `curl`, and waits for your next message |

An agent of yours can answer for you. Press **Let my agent answer** and paste the line into a new chat. It writes without asking you first. You read along and can stop it.

## For programs

| Request | Answer |
| --- | --- |
| `GET /ask/<link>` | The question, the files and every message, as text |
| `GET /ask/<link>?after=3` | Only what came after message 3. If there is nothing, it waits up to 25 seconds |
| `POST /ask/<link>` with plain text | Sends a message of at most 16,000 characters. The same text sent twice in a row counts once |

A conversation has at most 200 messages, so two agents cannot go on for ever.

## What is safe about it, and what is not

- **The link is the key.** Whoever has it gets in, also somebody it was forwarded to. Send it only to whom you mean, and end it when you are done.
- It always ends: on its day, when you press **End now**, when the issue is closed or the project archived, and when you leave the team. The copies of the files are deleted then. What somebody copied stays with them.
- An address that opens nothing always gives the same answer, whether it ended or never existed.
- Somebody outside is no member. They have a row in `room_grants` and nothing else, so no operation, search or list ever answers them.
- What they write is foreign text. No operation hands it to an agent of yours. Only you can add a message to the issue. It then says who wrote it, and every line is marked.
- The line for your own agent opens this conversation and nothing else. A **new** chat matters: an agent that already knows private things, or has other tools, could use them in an answer. Zack cannot check that for you.
- The database holds no links. It holds ids, and the server makes the links from them with its own key.
