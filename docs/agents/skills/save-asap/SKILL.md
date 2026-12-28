---
name: save-asap
description: Use /save-asap when the user asks to save this Claude Code or Codex chat to Zack for urgent filing, with an optional note.
---

## Stop rules

Only save on explicit request. Without local shell or chat log access, say `NOT SAVED: I cannot access this chat log.` Never retype or reconstruct a chat.

Run `zack save --urgent --from-command` once. The CLI reads the note from the log. Keep all user text out of the shell.

Return the exact output, including any warning or failure. Leave filing to Zack.
