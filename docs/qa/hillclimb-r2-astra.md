# Zack v2 · Rune desktop · Round 2

**Judge 1 · GPT-6.3 Astra High · 9.0/10 · NEEDS_POLISH**

I would keep the new handoff, roadmap, agent roster and overlays. I can now tell who gets live access, what they can read, how long access lasts and what Enter will do. The receipt confirms exactly that decision. The remaining gate failure is in the shared project list. I lost the ability to spot a slipping project while working in Inbox.

## Frozen rubric

| Dimension | R1 | R2 | Δ | Pixel evidence |
|---|---:|---:|---:|---|
| Linear-Grade Craft & Quietness | 8.6 | 8.9 | +0.3 | Setup fits a single line, Done collapses neatly and the palette has breathing room. Draft rows still have redundant outlines. |
| First-Glance Clarity (ui-rebalance-gate Cold Read) | 7.8 | 8.9 | +1.1 | The handoff, expiry, wake policy and dated milestones read clearly. Project health disappears outside Projects. An overdue diamond is called “ahead”. |
| Theme & Accent Cohesion | 8.9 | 9.1 | +0.2 | Four distinct surfaces preserve the decision hierarchy. The picker fits inside the rail. The light selection is the weakest. |
| Contrast, Readability & Typography | 8.2 | 9.0 | +0.8 | Stronger diagram text, progress fills and keyboard focus. Z-62 still trails off and the light duration control relies on a faint fill. |
| Zero-Friction Ergonomics | 8.0 | 9.2 | +1.2 | Scope is available at the decision, the receipt leads to Vault and shortcuts have explicit outcomes. Checking health now requires visiting Projects. |
| **Median** | **8.2** | **9.0** | **+0.8** | **8.9, 8.9, 9.0, 9.1, 9.2** |

The target is met for this judge. The gate separately protects status information. The visible loss of that information in a shared navigation surface is enough to withhold a pass.

## Evidence and limits

I opened all 16 requested native PNGs in the local image viewer and measured their original RGB pixels. No application source or scene descriptions informed this review. The brief gave the round, filenames and [prior findings](hillclimb-r1-astra.md), so this is a source-blind recheck with known states. No separate user-approved baseline was identified. I used the pre-round PNGs in Git at `398345f` for comparison. Each link below opens the R2 image from `c782ae3`. Its R1 counterpart has the same path under `398345f:docs/qa/rune-snaps/`, except for the new picker capture. I also spot-checked the light picker and four accent samples separately.

Coordinates are image pixels from the top left at 2880 × 1800, equivalent to 1440 × 900 at 2×. The table follows R1's count of filled primary actions and visible work groups, including partially visible groups. I count the persistent badge separately and exclude navigation, selected tabs and outlines. First y measures the start of useful content within the screen or active overlay. Changed capture states are marked separately.

## Cold read and fit

| Capture | First y R1 → R2 | Filled / groups R1 → R2 | What I came to do and what changed |
|---|---:|---:|---|
| [Inbox](rune-snaps/inbox-dark.png) | 88 → 88 | 1/3 → 1/3 | Decide the handoff. Scope adds one line. The complete answer set and footer still fit. |
| [After Enter](rune-snaps/script-enter-releases-z42.png) | 88 → 88 | 1/3 → 1/3 | Verify release and handle duplicates. The receipt fits in one line clear of the next answer. |
| [List](rune-snaps/issues-dark.png) | 123 → 123 | 0/5 → 0/5 | Find what needs me. Focus is distinct. Backlog still reaches the fold as a heading only. |
| [Board](rune-snaps/board-dark.png) | 147 → 147 | 0/6 → 0/6 | Compare queues. Done shrinks. All five open columns fit despite the longer Backlog card. |
| [Roadmap](rune-snaps/projects-roadmap.png) | 159 → 144 | 0/1 → 0/1 | Find missed dates. Four tracks, fixed milestone labels and the legend fit. |
| [Overview](rune-snaps/projects-overview.png) | 177 → 145 | 0/1 → 0/1 | Compare commitments, leads and progress. All four rows remain intact. |
| [Payments](rune-snaps/wiki-payments.png) | 189 → 189 | 0/5 → 0/5 | Learn the payment rule. Reading leads and four current facts now fit instead of three. |
| [Facts](rune-snaps/wiki-facts.png) | scrolled | duplicate → 0/4 | Check what changed. Open issues, rules, six facts and three backlinks fit together. |
| [Agents](rune-snaps/agents-connect.png) | 160 → 144 | 1/2 → 1/2 | Connect an agent or check its state. Setup is inline. Roster headings rise from y410 to y234. |
| [Vault](rune-snaps/vault-dark.png) | 168 → 156 | 0/2 → 0/2 | Audit access. Both tables fit. The grant and revoke controls separate cleanly. |
| [Light](rune-snaps/theme-light.png) | Inbox 88 | Inbox 1/3 | Read the handoff. White card and queue stay distinct, though selected surfaces are faint. |
| [Black](rune-snaps/theme-black.png) | Inbox 88 | Inbox 1/3 | Read the same decision. Black canvas, legible secondary copy and stable line breaks. |
| [Glass](rune-snaps/theme-glass.png) | Inbox 88 | Inbox 1/3 | Read the same decision. Tinted rail and pane edges leave the answer dominant. |
| [Glass picker](rune-snaps/theme-popover-glass.png) | picker ~1080 → 1114 | 0/2 → 0/2 | Pick a theme and accent. Four rows and five swatches fit above the trigger. The underlying Inbox remains visible. |
| [Palette](rune-snaps/palette-1.png) | 282 → 282 | 0/2 → 0/2 | Find an issue or run a command. All four items and six commands fit with room below the last keycap. |
| [Peek](rune-snaps/peek-dark.png) | 295 → 295 | 0/3 → 0/3 | Check the blocker and move between issues. State and individual shortcuts fit without pushing out the comment. |

R1's three theme frames showed a picker over All Issues. R2's base frames show Inbox with the picker closed. Their proper layout control is R2 dark Inbox. The open picker is bottom-anchored and its shorter height moves its top down without displacing work. No matched task gained a filled action or lost a visible work group. The Inbox badge stays in place. The project rail loses four status marks.

## Round 1 defect audit

### Handoff and result

- **Fixed.** In Inbox the queue and detail both name Stripe. The entire recipient fits on line two at y155. The Key row names live read-only access to webhooks and charges, matches Vault and retains the assurance about the key value. “Release with key for 8 h” shows both 1 and Enter, with the consequence still aligned at right.
- **Improved.** Selected 8 h against its track rises from 1.20:1 to 1.88:1 in dark. Black measures 1.84:1, Glass 2.12:1 and Light 1.20:1. The repeated duration on the button makes the decision clear even in Light. The selector itself could use a stronger selected edge.
- **Fixed on the shown path.** “Handled” and “Dismiss” separate clearing a question from finishing a task. Needs you drops 4 → 3, Handled rises 4 → 5 and the footer changes from 3 waiting, 2 active to 2 waiting, 3 active. At y1716 the receipt identifies Z-42, codex-hetzner, the start and the 8 h grant beside Open Vault. The no-key receipt is unshown.

### Navigation and issues

- **Regression and gate blocker.** The unexplained right-hand dots disappeared along with their meaning. In R1 at x401, y488/546/604/662 the four samples were tan, green, green and orange. All four now sample the dark rail background. The project squares still identify projects. Nothing beside Infra or Checkout distinguishes Off track from At risk. Overview and Roadmap retain those judgments. Restore them in the existing rows as quiet, right-aligned words, with no second set of dots or additional section.
- **Fixed in dark.** “Checkout agents” reads as one filter in List and Board. At x456–459, y186–221 the Z-42 focus tick measures 4.56:1 against its row. The checkbox remains separate. Cross-theme issue focus and draft appearance cannot be verified from the new Inbox frames.
- **Substantially quieter.** Both dashed draft frames remain in Todo at y1516 and y1588 and on Board at y912 and y1152. List border contrast falls from 4.38:1 to 1.49:1. They no longer dominate Needs you. Draft, author and Approve already distinguish these rows, so the extra perimeter can go.
- **Fixed with a residual cut.** Done now ends at y328 with a count and chevron. Z-62 gains the requested third line and keeps “uploader on” intact. It ends at “every import so support…”. The task is understandable. Cutting at “every import” or fitting the remaining purpose would read more cleanly.

### Projects

- **Fixed.** Month boundaries at x1544, 1875 and 2205 imply about 10.65 px/day. Jan 9 and Dec 19 fall near x1960 and x1736. Measured diamond centers are x1958.5 and x1734.5, within about two pixels of their dates. The previous 19 px early placement is gone. The Next milestone column keeps titles and dates off the axis, in agreement with Overview.
- **Fixed.** Completed fill #565e6c against #1e2229 measures 2.44:1, up from 1.24:1. The legend uses the stronger fill. Checkout reads as one fifth and Importer as one third, matching 2 of 10 and 2 of 6.
- **Remaining ambiguity.** The hollow diamond at y556 denotes an item explicitly marked “8 days late”. The legend calls it “Milestone ahead”. “Open milestone” covers both pending and past-due work.

### Wiki, Agents and Vault

- **Fixed.** “Based on 4 current facts” replaces the vague caption. The editing instruction is gone. “Linked to timeline” is less useful than a direct “View timeline” if interactive. The valid label now has about 18 image px of ink against 20 for the capital S in Stripe, up from 13. Both branches read clearly.
- **Capture gap closed.** The two Wiki images differ at **296,768 RGB pixel positions**, up from zero. The timeline moved up 640 image px. The Dec 4 “Launch on January 16” and Nov 28 “Support PayPal at launch” statements are visibly struck through at y1191 and y1267. Both have supersession dates and sources. The four current rows remain brighter with no strikes.
- **Fixed.** The setup panel has become a single line with one Copy connect prompt button. All six agents remain visible. At y765 claude-mara is Working Z-45 and Wake says “On assignment”. Current state and wake policy agree.
- **Fixed.** Vault separates “Grant machine access” from “Revoke” with distinct controls and a divider. All three Payments descriptions align at x1632 with Where. The first description is still well away from its key, but the shared alignment and spacing now make the pairing readable.

### Themes and overlays

- **Occlusion fixed in the available open views.** The Glass picker body ends at x424, inside the rail boundary at x440, down from x656. The supplemental [Light picker](rune-snaps/theme-popover-light.png) confirms the same fit. Only a shadow crosses the rail. Steel is named and checked. Other swatch names on focus or hover and the open Black picker remain unverified.
- **Fixed.** The palette caret ends at x922 and the S starts at x927, leaving four clear pixels. The V keycap ends at y1181, leaving 36 image px before the inside edge. “↵ Open” is visible on the selected row. Peek labels Z-42 “Needs you” and explicitly pairs J with Next and K with Previous.

### Contrast and coverage

Solid glyph interiors against adjacent fills give 5.92:1 for white on Steel in Inbox and Agents, 5.00:1 for the secondary outcome on Steel, 4.52:1 for the Inbox count and 5.34:1 for the selected palette ID. Supplemental dark Inbox samples for Cobalt, Ember, Emerald and Indigo change only the primary answer rectangle. Their primary text measures 5.07–5.48:1 and outcome text 4.57–4.68:1. Surface ratios elsewhere in this report describe visual separation. These samples do not certify every glyph or theme combination.

Static screenshots establish appearance and the illustrated outcome. They leave smaller windows, German text, shortcut execution, timing, connection completion, undo, alternate receipts and post-grant Vault state unverified.

MEDIAN_SCORE: 9.0 / 10

DELTA_VS_R1: +0.8 (8.2 → 9.0)

UI_REBALANCE_GATE: NEEDS_POLISH

## Round 3

1. **Restore project health in place.** Use small right-aligned health labels and preserve row height. Verify that Checkout and Infra can be distinguished from Inbox without opening Projects. This is the gate blocker.
2. Rename the hollow diamond “Open milestone” and strengthen the selected duration edge in Light.
3. Drop redundant draft outlines and end Z-62 at a complete clause. Recapture List with the same focus in Light, Black and Glass to close the comparison gap.
