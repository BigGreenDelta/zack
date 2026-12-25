# Obsidian vault in the Zack wiki

Copies a folder of Obsidian notes into the wiki, refreshes the copy, and writes
it back as a folder of notes. It uses the public API only and never writes to
the vault.

```sh
export ZACK_URL=https://zack.example.test ZACK_TOKEN=zk_...   # a personal token
bun tools/obsidian/main.ts import ~/notes --dry-run --report names.md
bun tools/obsidian/main.ts import ~/notes --page garden --project club
bun tools/obsidian/main.ts import ~/notes --page garden       # refresh: the same command
bun tools/obsidian/main.ts export garden ./notes-back
bun tools/obsidian/main.ts compare ~/notes ./notes-back
```

Without `ZACK_URL` and `ZACK_TOKEN` a dry run checks the folder only; with them it
also shows what a refresh would change. `--report` writes note names to a file and
prints numbers only. The import has one top page, `--page` (default: the folder's
name); `--project` and `--parent` place it the first time. An agent's token is
refused: its pages would be drafts and its changes suggestions.

## What becomes what

| Obsidian                                  | Zack                                                                  |
| ----------------------------------------- | --------------------------------------------------------------------- |
| Folder                                    | Parent page                                                           |
| `title`, else the file name               | Title; a first heading that repeats it is left out                    |
| `aliases`, title, file name               | Aliases (at most 20 of 80 characters; names used twice are not added) |
| `tags`, `status`, `type`, dates           | A line in the box at the top of the page                              |
| Other properties                          | Not shown, kept for the export                                        |
| `[[Note\|label]]`, `[label](Note.md)`     | `[label](/wiki/note)`                                                 |
| `[[Note#Heading]]`                        | The same with `#Heading`; Zack opens the page at its top              |
| `[[Nothing]]`                             | The same text, escaped, so Zack does not report a broken link         |
| `![[image.png\|300]]`                     | The uploaded image with its width                                     |
| `![[Note]]`, `![[file.pdf]]`              | A link to the page or file                                            |
| Callouts                                  | Zack's five kinds; the title is a bold first line                     |
| Files no note links to (canvas, base ...) | Uploaded and listed on their folder's page                            |
| `%% comments %%`, `^block-ids`, maths     | Shown as written                                                      |

Names starting with a dot (`.obsidian`), symbolic links and files over 10 MB are
not carried; the report lists them.

## Refresh

- Only changed pages are written. A renamed or moved note keeps its page, a
  deleted one is archived and comes back if the note does.
- A page someone changed, archived or deleted in Zack is left alone and listed as a
  conflict, every time, until the vault holds the same text (export, copy it over)
  or `--overwrite "Folder/Note.md"` (or `all`) replaces it. Zack keeps the versions.
- Pages are marked as copies and fixed, so agents suggest instead of write, and are
  not up for review for two years.
- A refresh that stopped half-way is run again.

## How nothing gets lost

What a page does not show is in one packed file linked from the top page: hidden
properties, the original form of links and callouts, file times. **Keep that file.**
The import undoes its own steps for every note and compares the result with the
note; where they differ it keeps the whole note there. An export therefore returns
the same bytes for every page nobody changed. For a changed page it returns the
Zack text with the note's own properties, links and callouts. Pages made in Zack
come out as new notes, and a page's current state, agent notes and log are added as
sections at its end.

## Checks

```sh
bunx tsc -p tools/obsidian
bun run test tools/obsidian
```
