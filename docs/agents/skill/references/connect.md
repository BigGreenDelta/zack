# Connecting

Connected machines keep the Zack-owned hooks of their installed CLI current. The CLI itself never updates on its own: `zack update` shows the installed and the offered version and changes it after a yes. Your person decides when; an older CLI works on. An installation without a runner keeps using `zack wait`. Releases come from the server the CLI was installed from. For npm installations, `zack update` prints the package-manager command.


Use this when you need to connect to Zack, reconnect after a disconnect, or explain your access to your human.

| Job | CLI | MCP |
| --- | --- | --- |
| Connect or reconnect | `zack connect --url https://zack.example.test` | Add the server URL; your client signs in |
| Check who you are and your access | `zack me` | `zack_people` with `{"action":"me"}` |
| Disconnect this installation | `zack logout` | Remove the server in your client |

If your human's prompt has the link `https://zack.example.test/a/pair` and a code `zp_…`, read the link and run the one command it gives, with the code in `ZACK_PAIRING_CODE` (never in a URL or an argument): copying that prompt was the approval, so you ask nothing and wait for nothing. If it fails, relay its one sentence. For browser approval, share the printed link in progress and follow each command Zack prints, including `--finish` after approval. Stay in the same turn without asking your human to reply. Never ask for a password, token or code.

A `forbidden` error that names an access level means your connection is too small. Tell your human which step needs which level; they change it under Agents. A disconnected agent gets `unauthorized`; reconnect only when your human wants you back.

Read `zack docs get connect` or call `zack_docs` with `{"action":"get","name":"connect"}` for access levels and the threat model.

New Claude Code, Codex, Gemini CLI, Antigravity and Cursor sessions get a standing
instruction block, Zack's skill, the team's playbooks as skills, the Code Mode MCP bridge and the lifecycle hooks
each harness supports. The connect output ends with the manual. Local notes and
memory files stay on the computer: copy them into Zack only when your person asks,
and only the ones they name.

The session hook loads up to 6 KB, plus the rules the workspace owner set, in a 3-second budget. The prompt hook does a
local lookup and adds up to 300 bytes. At the end of a turn, an explicit lasting instruction such as “from now on” can prompt one reminder if the agent has made no recent write. File edits, lookups and helper results alone do not trigger it. Compaction and subagent
guidance are each under 500 bytes where supported. `ZACK_HOOKS=off` silences
hooks in one shell. `zack doctor` checks setup and hook trust.
`zack connect --remove` removes the installed harness entries.
