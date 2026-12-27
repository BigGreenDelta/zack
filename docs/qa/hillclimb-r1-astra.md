# Zack v2 · Rune desktop · Round 1

**Independent judge 1 · GPT-6.3 Astra High · 8.2/10 · NEEDS_POLISH**

I can see who is waiting, which answer will start the work and who takes over. I have to look in a different screen to learn what the live key permits. The strongest part of the design is the set of answers with consequences aligned on the right. Keep that structure.

## Frozen scores

| Dimension | /10 | Reason |
|---|---:|---|
| Linear-Grade Craft & Quietness | 8.6 | Strong type hierarchy, consistent gutters, disciplined tables. Draft outlines, the connect panel and a cramped palette edge break the rhythm. |
| First-Glance Clarity | 7.8 | One or zero primary actions throughout. Unexplained health dots, ambiguous access scope and contradictory agent state make several decisions harder. |
| Theme & Accent Cohesion | 8.9 | Light, graphite, absolute black and tinted Glass are distinguishable with stable geometry. The selection cue almost disappears in the list. Only Steel is shown applied. |
| Contrast, Readability & Typography | 8.2 | Sharp main text and clean numerical alignment. Very small diagram labels, subtle progress fills and a cut title lose information. |
| Zero-Friction Ergonomics | 8.0 | One obvious answer and one obvious copy action. Enter is undisclosed at the handoff, the receipt omits the grant, and some keyboard hints require interpretation. |

Median of the five scores in ascending order is the third of 7.8, 8.0, **8.2**, 8.6, 8.9. Target 9.0. This is one judge's baseline.

## Scope and cold read

I inspected only the 15 requested native PNGs after reading the two skill briefs and the vision. The local image viewer opened the original files. I measured pixels read-only. All coordinates below are **2880 × 1800 image pixels from the top left**. Divide by two for a 1440 × 900 layout. Suggested layout changes use logical px. The provided filenames disclose the states. No source, previous reviews or comparison builds informed the scores.

No approved captures were supplied for blind comparison. For **every** row the approved counts are unknown → the current counts below. The first coordinate is the approximate start of the first useful content, excluding navigation. Counts are prominent filled actions / visible work groups, excluding chrome, selected tabs, outlined actions and the persistent Inbox badge. Groups include partially visible sections. The last column records fit and proposed moves. No changes were made to the UI.

| Current capture | First y | Actions / groups | First impression, fit and proposed move |
|---|---:|---:|---|
| [inbox-dark.png](rune-snaps/inbox-dark.png) | 88 | 1 / 3 | Decide a handoff. Queue, collapsed Quiet and answer fit. Keep the recipient intact and bring scope into the answer. |
| [script-enter-releases-z42.png](rune-snaps/script-enter-releases-z42.png) | 88 | 1 / 3 | Resolve a duplicate import. Previous result fits in one toast. Include what access was granted there. |
| [issues-dark.png](rune-snaps/issues-dark.png) | 124 | 0 / 5 | Triage by state. Backlog heading alone reaches the fold. Draft frames interrupt scanning. |
| [board-dark.png](rune-snaps/board-dark.png) | 147 | 0 / 6 | Compare queues. Done is collapsed. Z-62 loses its ending. |
| [projects-roadmap.png](rune-snaps/projects-roadmap.png) | 159 | 0 / 1 | Find slipping deadlines. Four tracks fit. Labels float across unrelated months. |
| [projects-overview.png](rune-snaps/projects-overview.png) | 177 | 0 / 1 | Compare health, commitments and leads. All four rows fit. Nothing extraneous. |
| [wiki-payments.png](rune-snaps/wiki-payments.png) | 188 | 0 / 5 | Read how payments work. Only three facts fit. The editing hint competes with the introduction. |
| [wiki-facts.png](rune-snaps/wiki-facts.png) | 188 | 0 / 5 | Same article and fold. I cannot inspect the superseded facts in this frame. |
| [agents-connect.png](rune-snaps/agents-connect.png) | 160 | 1 / 2 | Connect an agent and check who is online. Setup occupies a banner above six existing agents. Merge it with the roster header. |
| [vault-dark.png](rune-snaps/vault-dark.png) | 168 | 0 / 2 | Review and revoke access. Both tables fit. Move key descriptions closer to their names. |
| [theme-light.png](rune-snaps/theme-light.png) | 1080 | 0 / 2 | Pick a theme and accent. All choices fit. Popover masks the list's identifiers. |
| [theme-black.png](rune-snaps/theme-black.png) | 1080 | 0 / 2 | Same two choices. True black is convincing. Same occlusion. |
| [theme-glass.png](rune-snaps/theme-glass.png) | 1080 | 0 / 2 | Same two choices. Tinted pane and top edge are perceptible. Same occlusion. |
| [palette-1.png](rune-snaps/palette-1.png) | 282 | 0 / 2 | Find an item or run a command. Last keycaps barely clear the bottom. |
| [peek-dark.png](rune-snaps/peek-dark.png) | 294 | 0 / 3 | Inspect an issue without losing my place. Handoff, description and comment fit. Pair each key with its action. |

**Gate judgment.** The current screens meet the filled-action cap. The persistent setup banner, reading-mode editing instruction and unexplained state marks fail the cold read. Changes against an approved baseline, 1024 × 700 fit, German layout, keyboard behavior, actual elapsed times and next-frame response remain unverified. The two Inbox states show an outcome, not a timed test. The agent capture stops before paste and confirmation.

## Findings and smallest fixes

### Handoff and result

- **inbox-dark.png**, first queue item at x528–981, y114–176. The line breaks inside “codex-hetzner”. The question also omits Stripe in both the queue and detail heading. Use “Hand Stripe webhooks to codex-hetzner?” and keep the handle together.
- **inbox-dark.png**, Key / Access at x1449–2537, y488–662 and primary answer y852–932. “Payments, value stays in the vault” omits the live read scope visible in **vault-dark.png**, Payments row y714. The selected 8 h fill is only 1.20:1 against its track. Use “Live · webhooks and charges · read only”, retain the vault assurance in the expiry hint, and echo the selection in “Release with key for 8 h”. Keep 1 and show ↵ next to it if Enter invokes this answer.
- **inbox-dark.png** and **script-enter-releases-z42.png**, queue subheading at y727 / 569 and footer “Done” at y1308 / 796. “Quiet” does not tell me where cleared questions go. “Done” can sound like completing the underlying task. Name the group for its actual contents and label the action “Dismiss question” if that is its effect.
- **script-enter-releases-z42.png**, bottom-right toast x2052–2840, y1672–1760. The count correctly drops 4 → 3 and the next question appears, but “Released” confirms only the worker. Use “Z-42 · codex-hetzner started · key for 8 h” with the existing Open Vault link when a grant was made. State “no key” for the other path. Keep revocation in Vault.

### Shared navigation and issues

- **inbox-dark.png, script-enter-releases-z42.png, issues-dark.png, board-dark.png, projects-roadmap.png, projects-overview.png, wiki-payments.png, wiki-facts.png, agents-connect.png, vault-dark.png, theme-light.png, theme-black.png, theme-glass.png, palette-1.png, peek-dark.png**, project rail x48–408, y480–669. Project squares on the left and unlabeled health dots on the right create two color codes per row. Only Overview explains the second. Replace right dots with compact “At risk”, “On track”, “Off track” text in the existing space. Keep the project squares.
- **issues-dark.png, board-dark.png, theme-light.png, theme-black.png, theme-glass.png**, filter strip x1039–1255, y48–74. “Checkout, agents” looks like two tabs or a list. Name the saved filter “Checkout agents” if it selects that intersection.
- **issues-dark.png, theme-light.png, theme-black.png, theme-glass.png**, Z-42 row x456–2848, y168–240. Highlight versus adjacent surface measures 1.09, 1.07, 1.10 and 1.16 to one respectively. The empty checkbox is stronger than the row cue. Give keyboard focus a 2 logical px inset accent tick. Preserve the checkbox and quiet hover.
- **issues-dark.png, theme-light.png, theme-black.png, theme-glass.png**, Todo y1516–1652, and **board-dark.png**, Todo x1845–2270, y912–1380. The two dashed enclosures draw more attention than Needs you. Keep Draft, author and Approve. Use the ordinary row/card boundary.
- **board-dark.png**, Backlog Z-62 x2302–2728, y392–620. “uploader o…” cuts a word with free space below. Allow a third title line before truncating. Far right x2752–2840, y128–1760, Done reads as a tall empty well. Put a disclosure chevron by its count and end the outline after the count.

### Project dates and progress

- **projects-roadmap.png**, Importer y344 and Infra y536. January starts at x1668 and February at x2064, about 12.8 px/day. Jan 9 belongs near x1770, but its diamond centers at x1751. Dec 19 belongs near x1502, but its diamond centers at x1483. Both are about **19 image px early**. Their bar ends agree with the dates in **projects-overview.png**, Target y349 and y528. Center each diamond at its date even at the bar end. Allow its outline to extend beyond the bar.
- **projects-roadmap.png**, milestone text y248, 344, 440. “Dec 30” sits near March, “Jan 9” under February and “Jan 23” left of the Mobile app bar near December. Use one fixed Next milestone column after Health with the date beside the name. Reserve the scaled axis for marks.
- **projects-roadmap.png**, Checkout x1005–1602, y248 and Importer x890–1477, y344. Progress fill #2e3238 versus #1e2229 measures 1.24:1. Brighten just the completed segment and its legend sample until its end is easy to locate. Keep **projects-overview.png** counts and exact labels as the reference.

### Wiki and access

- **wiki-payments.png** and **wiki-facts.png**, below Payments at y257. “Compiled truth” is vague and “Type [[” is an editing instruction above reading content. Use “Based on 4 current facts” linked to the timeline. Show the syntax hint on edit focus.
- **wiki-payments.png** and **wiki-facts.png**, flowchart x1308–2436, y578–758. “valid” has about 13 image px of ink height versus 20 for “Stripe”. Raise branch labels to the node size and use the panel's spare vertical space for a slightly larger diagram.
- **wiki-payments.png** and **wiki-facts.png**, timeline y1458–1783. Decoded RGB comparison found **zero differing pixels across the entire frame**. Both show three rows under “4 valid, 2 superseded”. This is a capture gap. Recapture the second with the timeline scrolled into full view before judging history or undo.
- **agents-connect.png**, x636–2668, y160–328. The bordered setup block takes 84 logical px plus 40 more before the table headings. Remove the enclosing panel, align the copy button with the roster heading and retain the one-line paste instruction. Keep one filled action.
- **agents-connect.png**, last row y940, State and Wake. “Working Z-45” beside “Asleep, wakes on assign” describes opposite current states. If Wake describes policy, use “On assignment”. If asleep is live, show that state and distinguish assigned from working.
- **vault-dark.png**, Active access x2306–2652, y314 and 404. “Extend to machine” and “Revoke” read as one phrase with unclear scope. Give them a divider and name what changes, e.g. “Grant machine access…” if that is the action. In Payments y714–842 the first key ends at x1038 and its description starts at x2237. Left-align descriptions under the existing Where column at x1572.

### Theme picker and overlays

- **theme-light.png, theme-black.png, theme-glass.png**, picker x16–656, y1052–1624. Its right edge overshoots the sidebar by 216 image px, leaving a detached Todo “6” and a slice of the second Draft badge. For an unobstructed live preview, stack four compact thumbnail rows within the rail. At y1516 only Steel is named. Reuse the caption to name the focused or hovered swatch.
- **palette-1.png**, search field x920–940, y282–318. The caret at x920–922 touches the S at x923. Inset the placeholder by 2 logical px. Bottom-right y1146–1188, the V keycap ends about 6 image px above the frame. Reserve 8 logical px below the last complete row. Show “↵ Open” at the right of the highlighted issue, where command shortcuts already sit.
- **peek-dark.png**, footer x904–1158, y914–950. “J K next, previous” requires positional decoding. Use “J Next   K Previous”. The header at x920–1030, y294–322 shows only an orange target and ID for a blocking question. Append “Needs you” in the available space.

### Contrast spot checks

Sampled solid glyph interiors against adjacent flat fills using sRGB relative luminance. White on Steel in **inbox-dark.png** and **agents-connect.png** measures 5.43:1. The Inbox numeral on ember measures 4.52:1 in **theme-light.png**, **theme-black.png** and **theme-glass.png**. Selected Z-42 metadata in **palette-1.png** measures 4.54:1. Preserve those narrow margins. The low ratios above describe adjacent surfaces, not text failures. These samples do not certify every glyph or accent.

MEDIAN_SCORE: 8.2 / 10

UI_REBALANCE_GATE: NEEDS_POLISH

## Top 5 visual fixes for Round 2

1. Put Stripe, live read scope, duration and the Enter cue in the existing handoff. Confirm the duration in the receipt.
2. Correct both endpoint diamonds and give milestone dates a consistent column outside the time axis.
3. Fold agent setup into the roster header and resolve Working versus Asleep.
4. Replace unexplained project health dots with words and mark keyboard focus consistently across themes.
5. Remove competing draft frames and give the long Backlog title a third line.
