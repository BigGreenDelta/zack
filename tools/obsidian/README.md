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
name); `--project` and `--parent` place it the first time, later it stays where
people moved it. An agent's token is refused: its pages would be drafts and its
changes suggestions.

Two more words for `import`: `--allow-archive` and `--final`, see below.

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
| `![[drawing.svg]]`                        | A link to the file: Zack shows no SVG pictures                        |
| Callouts                                  | Zack's five kinds; the title is a bold first line                     |
| Files no note links to (canvas, base ...) | Uploaded and listed on their folder's page                            |
| `%% comments %%`, `^block-ids`, maths     | Shown as written                                                      |

Names starting with a dot (`.obsidian`), symbolic links, files over 50 MB and
notes over 9 MB are not carried; the report lists them.

## Refresh

- Only changed pages are written. A renamed or moved note keeps its page, a
  deleted one is archived and comes back if the note does. A note counts as renamed
  when at least half of its own lines are the same; properties, headings and an equal
  file name alone do not count.
- A folder without notes, or one where more than 10 notes and more than a fifth of
  them are gone, stops the refresh before it writes. `--allow-archive` goes on. A dry
  run prints the numbers either way.
- A note with other people's pages below it is not archived but listed.
- A page whose address was changed in Zack is found by its old one.
- A page someone changed, archived or deleted in Zack is left alone and listed as a
  conflict, every time, until the vault holds the same text (export, copy it over)
  or `--overwrite "Folder/Note.md"` (or `all`) replaces it. Zack keeps the versions.
- Pages are marked as copies and fixed, so agents suggest instead of write, and are
  not up for review for two years.
- A refresh that stopped half-way is run again. Do not run two at once: the one that
  started first stops with "another refresh is running", and nothing is lost.

## Moving for good

`import ~/notes --page garden --final` makes ordinary pages: without the box at the
top (its tags and dates are then only in the export), not fixed, reviewed like any
other page. Pages someone changed in Zack keep their text and are listed as conflicts.
After that every import into `garden` is refused, so nothing overwrites what is
written in Zack. The export still brings everything back.

## How nothing gets lost

What a page does not show is in one packed file linked from the top page: hidden
properties, the original form of links and callouts, file times. **Keep that file.**
The one before it is kept for one more refresh, so the top page's last version can be
restored.
The import undoes its own steps for every note and compares the result with the
note; where they differ it keeps the whole note there. An export therefore returns
the same bytes for every page nobody changed. For a changed page it returns the
Zack text with the note's own properties, links and callouts. Pages made in Zack
come out as new notes, and a page's current state, agent notes and log are added as
sections at its end. Archived pages are left out, live ones below them are not. Pages
moved out of the import in Zack are listed as `unreached`. Nothing is written outside
the target folder.

## Checks

```sh
bunx tsc -p tools/obsidian
bun run test tools/obsidian
```
