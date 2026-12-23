# Zack design: glass over metal

For everyone building UI, web and desktop. This is the new design; "Classic" at the end says how
the one from before 0.10 lives beside it. The system lives in `apps/web/src/styles.css` (tokens
and materials) and `apps/web/src/ui` (components); every piece is on `/styleguide`. Brand assets
are in `docs/brand`; the wordmark is never redrawn.

## The idea

You open Zack to see what only you can decide, release it with one click and see who goes on.
So one question lies on top, large, with the recommended answer as the one polished key. The
tasks lie beside it. At the foot sit the people and agents at their desks: who works, who hands
over to whom, who stands still until you act. Everything else is one menu away.

Liquid chrome lies behind everything. Glass is structure: a page lies in a pane whose rim bends
what is behind it. Metal is what you press. The interface itself has no colour; colour always
means something: something needs you, someone is at work, something is stuck.

Zack has no assistant and no chat in the app. AI is only the agents people connect.

## Tokens

Two looks, dark and light, and by default the device decides ("Ansicht anpassen", `Shift+V`).
`apps/web/src/looks.css` redefines the tokens below for the light one; on
the desktop every token in `apps/desktop/src/theme.rs` reads the look (`theme::pick`). A screen
stays correct in both when it uses tokens: `contrast` for overlays (`border-contrast/35`),
`sheet`, `popover`, `control`, `scrim` for surfaces, `glut-ink` and `strom-ink` for tinted text.
Raw `rgb()` or `white` in a class is right only on a coloured fill.

| Token | Value | Use |
| --- | --- | --- |
| `ink` | `#0c0d10` / `#dfe3e9` | The ground behind the metal |
| `text`, `text-2`, `text-3` | `#f2f3f5` / `#17181b` and two steps down | Headline, secondary, tertiary. Nothing fainter carries text. |
| `glut` | `#ff8d68` / `#b8380c` | Needs you, urgent, destructive |
| `lamp` | `#ffc04a` / `#eea21a` | Somebody is at work. Nothing else. |
| `bernstein` | muted sand | Blocked, and not by you |
| `minze` | muted green | Checked, listening |
| `strom` | cool steel | Focus, selection, links |
| Beads | eight hues, toned down (`@zack/core/project-identity`) | A project's own colour. The server gives each new top-level project one no other active project wears; subprojects wear a lighter or deeper shade of their parent (`ui/hue.ts`). |
| `fill-1/2/3`, `line`, `line-strong` | tints of the contrast colour | Tints and hairlines on glass |

Type: Instrument Sans Variable at weights 450 / 550 / 650, Geist Mono for ids, keys and tokens;
both are bundled, nothing is fetched at runtime. Sizes: question 24 to 29, page 28, panel 22.5,
title 16.5, lede 16, body 15, meta 13.5, eyebrow 12.5. Radii: 12 control and row, 15 key on a
card, 24 window, 26 card, 999 capsule. Easing: `--ease-out` for everything that settles,
`--ease-pop` for the done ring and the day block.

## Materials

On the plain surface every one of them is flat: a hairline and an even fill, nothing behind it.

| Material | Utility | Where |
| --- | --- | --- |
| Pane | `glass-pane` | What a page lies in, the desks |
| Dense pane | `glass-dense` | What lies on top: the card, the tabs, the close button of the room |
| Sheet | `glass-sheet` | Dialogs, the task panel, menus, the palette |
| Float | `glass-float` | Toasts, the tray, the selection bar |
| Tile | `glass-tile` | A card inside a page |
| Lit strip | `glass-lit` | The selected row or item |
| Well | `well` | Anything you type into, code, the player |
| Key | `key` | Every button: brushed metal with a bright top edge that gives way when pressed |
| Polished key | `chrome-face` | The one answer that is meant, the primary button |

The backdrop is one pre-blurred picture of the metal, tinted per look. In Chromium a pane marked
`data-lens` refracts it at the rim (`ui/lens.ts` draws one displacement map per size); elsewhere
it is plain frosted glass. The pointer is a lamp: it moves the metal by a few pixels and lights
keys marked `data-key`. The glass of the page is its own layer behind `main`, because a filtered
backdrop would hold every `fixed` child; on a phone, where the page scrolls, panes only tint.
Reduced transparency turns every pane solid.

## Rules

1. A row is one line: a ring, the title, the few facts that matter now, a face. The ring carries
   the state: open, at work (lamp, breathing while it is an agent), blocked (Bernstein), needs you
   (Glut), done (filled). In a narrow list the facts move under the title.
2. One polished key per view: the recommended answer or the primary action. Everything else you
   press is a plain key or text.
3. The lamp burns only while someone works: a started task that moved lately (agents 24 hours,
   people 72) or a running timer. The rule is in `packages/core/src/desks.ts`, once for both apps.
   Never draw work nobody does.
4. Urgency is an edge light (`edge-glut`), never a badge. Blocked is a Bernstein ring and the
   reason on the row. An agent's run: the live bar while it runs, then a dot: Glut when it needs
   you, Bernstein when it is blocked, grey when it ended without a result.
5. Drafts stay dashed until a human approves them. An agent's records (notes for its own
   work) are visibly agent-made and never count as waiting.
6. Heute says how far the day is in words ("3 von 22 erledigt"), in the meta line.
7. Text holds 4.5:1 against what is actually behind it. Measure from pixels when a new surface
   sits over the lights (screenshot with the text hidden, compare each text box).
8. An agent is a small robot on a square plate, a person their initial on a disc. No sparkles, no
   gradients in colour, no emoji.
9. Every control shows a Strom focus ring on keyboard focus. Nothing depends on hover: on
   touch, row actions are visible and controls grow to 40 px and more.

## Layout

- **Bar.** The wordmark, four places in one capsule of glass (Aufgaben, Wiki, Projekte, Verlauf)
  and at the end the timer, new task (`C`), search, "Ansicht anpassen" and one menu with
  everything else: the other places, settings, shortcuts, the desktop app, signing out. Compact
  (`[`), the places show their icons only. A new destination is
  one line in `shell/nav.ts`; the budget in `docs/simplicity.md` keeps both lists short.
- **Start (`/`).** Everybody's open work in groups: Braucht dich, In Arbeit, In Review, Offen,
  Wartet; Backlog, Entwürfe and Heute erledigt are folded. By project instead, my day
  (`/?heute=true`), the board and the list with filters (`/alle`) are behind "Nach Stand". Beside
  it lies the pile. A click on a task that waits for you brings its card up.
- **Pile.** One card, one question, as tall as its column; two more look out below it. The header
  shows who asks, and for a hand-over both faces with an arrow. Recommended answer polished,
  short refusals side by side, your own words in the field below. It stays beside the tasks and
  projects; wiki, history and every other page take the whole width. Two directions: right is yes
  (the recommended option), left is no or not now. What cannot be undone only arms on a swipe and
  asks once more; a click on its key does it. "1 von 4" opens the same cards as rows. Records
  nobody waits for lie folded under it as "Notiert". Cards, order and keys: `docs/INBOX-CARDS.md`.
- **Desks.** The shelf at the foot of every page: you, the people (always in the same place), the
  agents by what they do, a free desk. A press shows that person's tasks, a task dropped on a desk
  is theirs. While a task is held, a tray at the right edge takes it for my day, the backlog, the
  pinboard or a project.
- **Team room (`/team`).** The same desks with room to move. Whoever is stopped on you walks to
  your desk and stands there with a question mark; answer and they walk back. A hand-over lies as
  a parcel between two agents, with the same "Freigeben" as its card. Esc or "Team schließen"
  leads back to where you were.
- **Task panel.** A sheet in the place of the pile, so the desks stay in reach.
- **Page.** Title, one meta line, at most one row of controls, then content, all on the same
  left edge; a list, a table or a card is up to 760 px wide like the header above it. Only boards, the
  wide table, the graph and a product's Sales | Produkt columns take more. Everything in a
  toolbar is `h-bar` high (36 px, 44 px on touch) and the row scrolls sideways on a phone
  instead of wrapping (`ui/Toolbar`). Facts in the meta line are separated by `ui/MetaLine`, so
  no middot is left at the end of a wrapped line. A hint that repeats on every row ("Stand
  schreiben …", "Rückgängig machen") is shown on hover and focus, or as an icon, and has a place
  in the row's menu for touch. Project rows show one count in one format.
- **Phone.** The four places take a row of their own under the wordmark. On the start the card
  comes first and fills the screen, the tasks follow below it. The desks float at the foot and
  scroll sideways, with "Team" first. Panels are bottom sheets that drag down to close. Inputs
  are 16 px so nothing zooms, safe areas are padded, and the composer sits on the keyboard. The
  graph is a list of links there (two tasks joined by the relation).
- **Peek.** Space on the focused row opens a small sheet over the list (560 px, 80 % of the
  height at most): id, status, project, person and date, the blocker, the current Stand, the
  description and the last three comments, with Erledigt, Heute, Backlog and Öffnen at its
  foot. What the row knows shows on the first frame; the rest fills in. Space or Esc closes it
  and the cursor and scroll stay where they were; Enter opens the full panel.
- **Selection bar.** Selecting several rows floats a glass capsule at the bottom centre: the
  count in a badge, "Aktionen" and "Auswahl aufheben" (Esc) as glass chips, 36 px and
  44 px on touch. It rises in once and stands still under reduced motion.
- **Timeline.** Newest on top, elapsed time drawn as distance, three zoom levels. Milestones
  carry a Strom ring.
- **Download page** (`/desktop-app`, public). The one place that shows the chrome itself: app
  icon and textured wordmark over the backdrop. One sheet for the visitor's system with one
  chrome action (copy the install command; the download where there is no installer), the
  archive as the second choice, other systems as tiles below.

## Motion

Motion says what happened; it never decorates. Press scales to 0.975 in 100 ms and settles back
in 160 ms (`press`). Sheets, the
panel and the palette settle in 280 to 460 ms on `--ease-out` and can be interrupted at any
point. Finishing a task by click fills the ring, strikes the title and collapses the row; the same
action from the keyboard is instant, because nothing may slow keyboard work. The figures move in
two frames, and only while someone works; a walk across the room takes at most 2.6 seconds. Under `prefers-reduced-motion` movement becomes a short fade and the
backdrop stands still.

## Sound

On by default at a barely-there level, with one per-device switch in Settings ("Sounds on this
device"). Glass and warm wood cues built with Earshot (`scripts/sound/`), shared byte-for-byte
between web and desktop: primary button press, toggle switch, completing a task, clearing an Inbox
card, dropping a drag, copying, async completion and errors. Silent before the first interaction,
while backgrounded or unfocused, and under `prefers-reduced-motion`. Hover, typing and navigation
never sound.

## Copy

Informal, short, no exclamation marks, in both languages. German says "du": "Alles erledigt." when a list is empty.

## Native (desktop app)

The desktop app (Rune) follows the same frame, words, keys and rules; the figures come from
`packages/core/src/desk-figures.json`, the desk rule from the shared cases in
`packages/core/test/desks.cases.json`. It paints the metal and bends it with Rune's own lens, the
same on macOS, Windows and Linux; the system's window material stays off, because it would cover
the metal. The app icon is `docs/brand/app-icon-1024.png`.

## What people set, and Classic

"Ansicht anpassen" is one small sheet: design, surface, look, density, start page, accent, and
three switches (desks, the question that comes first, compact navigation). It is not modal, so the
app itself is the preview, and one press puts everything back. Nine choices is the limit
(`simplicity-budget.json`); a new one replaces one.

- **The rules** are in `packages/core/src/view.ts`, once for web and desktop, with shared cases in
  `packages/core/test/view.cases.json`. Each design keeps its own frame (start page, desks, pile,
  compact); surface, look, density and accent hold for both.
- **Kept per device**, never on the account: on the web in the cookie `zack_view`, so the server
  draws the right frame and nothing jumps, in the desktop app in its settings file.
- **Surface** is glass or plain. Plain is pure white by day and pure black at night: no picture, no
  blur, no chrome, no glow, only hairlines and, by day, one soft shadow under what lies on top.
  Nothing moves when it changes, because it is only other values for the same variables
  (`apps/web/src/plain.css`, `classic/plain.css`, under `[data-surface="plain"]`). Until somebody
  chooses, it is glass, except in Classic by day, which was always plain white. The sheet shows
  what is on the screen, never the word "automatic". Meaning keeps its colour on plain ground:
  Glut, Bernstein, Minze and the lamp.
- **Density** moves rows and the space inside the page (`--row`, `--spacing` in `view.css`); the
  frame keeps its size, and a thumb keeps its 44 px.
- **Accents** are metals (graphite, titanium, copper, petrol), muted on purpose. They tint Strom
  and the polished key. Glut, lamp, Bernstein and Minze never change: they mean something.

**Classic** is the design up to 0.9: the rail, Heute as the start, the Inbox and the team as
pages. Glass is night with coloured lights, or the same lights by day; plain is black or white. It is not a skin on top of the new one: it has
its own sheet (`apps/web/src/classic/classic.css`, `light.css`, `plain.css`) with the same token and utility
names, and only one of the two sheets applies at a time. Shared components are written once.
Where they differ:

- A detail of style is a class with `glass:` or `classic:` in front; each sheet knows both. `glass:` means
  the new design here, whatever its surface.
- Another structure is a branch on `useClassic()`, and Classic's part lies in
  `apps/web/src/classic/`.
- `main` is the same element in both frames, so switching keeps scroll, drafts and open rows.
- What Zack can do is the same in both. A new place needs a line in `shell/nav.ts` and in
  `classic/nav.ts` (a test compares them), a new screen a look at both designs, and
  `scripts/view-audit.ts` walks every page, choice and size in a real browser. It also checks
  that plain ground is exactly `#fff` or `#000` and that nothing on it shines.
- Classic got no chat and no sparkles back: rule 8 and "no assistant in the app" hold there too.
