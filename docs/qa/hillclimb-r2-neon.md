# Zack v2 — Blinded Design Hillclimb Round 2 Critique

- **Judge:** Judge #2 — Blinded Design Hillclimb & Zero-Friction Visual Critic (Gemini 4 Neon High)
- **Protocol:** Strictly blinded visual inspection of all 18 fresh Round 2 rendered native Rune desktop PNGs in `/home/leo/zack-v2/docs/qa/rune-snaps/` (zero source code read)
- **Baseline:** Round 1 Judge #2 (`hillclimb-r1-neon.md`): `MEDIAN_SCORE: 7.8 / 10` (`NEEDS_POLISH`)

---

## Scorecard (Frozen Hillclimb Rubric — Round 2 vs Round 1)

| # | Dimension | R1 | R2 | Delta | Verdict |
|---|---|---:|---:|---:|---|
| 1 | **Linear-Grade Craft & Quietness** | 7.8 | **9.2 / 10** | **+1.4** | Flagship native restraint across all 18 screens; clipping, alignment, shortcut mismatch, truncation, and dot collisions all cleanly resolved. |
| 2 | **First-Glance Clarity (`ui-rebalance-gate` Cold Read)** | 8.3 | **9.4 / 10** | **+1.1** | Every screen cleanly serves 1 job with ≤1 filled button; `wiki-facts.png` shows full timeline + struck-through superseded facts; read-mode hint gone; all row/header actions clearly affordanced. |
| 3 | **Theme & Accent Cohesion** | 6.4 | **9.0 / 10** | **+2.6** | Subtle Glass now delivers authentic graphite ground + tinted pane + 1px specular top light edge + frosted popover; unobstructed Light/Dark/Black/Ember/Cobalt shots all cohere cleanly. |
| 4 | **Contrast, Readability & Typography** | 6.6 | **8.9 / 10** | **+2.3** | Pervasive dark & light muted ink, table headers, Mermaid typography, Ember/Cobalt CTAs, and struck-through superseded facts all cleanly legible; only minor nit is dark-mode Steel CTA fill sitting slightly lighter than Pure Light's deeper Steel. |
| 5 | **Zero-Friction Ergonomics** | 8.0 | **9.4 / 10** | **+1.4** | Dynamic `"Release with key for 8 h"` + `[1]`/`[↵]` keycaps, tactile `Access` pills, ghost-pill `[Open Vault]` toast & `[Grant machine access] \| [Revoke]` actions, and unified `Ctrl K` / `Shift V` make both North Star flows AirPods-effortless. |

- **MEDIAN_SCORE:** **9.2 / 10** *(sorted: 8.9, 9.0, 9.2, 9.4, 9.4; mean: 9.18 — **+1.4 median / +1.76 mean vs R1 `7.8 / 10`**)*
- **UI_REBALANCE_GATE:** **PASS**

---

## Round 1 Defect Verification Ledger

| R1 Issue | R2 Visual Evidence | Status |
|---|---|---|
| Subtle Glass read as flat opaque dark grey | `theme-glass.png`, `theme-popover-glass.png` — distinct dark graphite outer inset ground, cool-slate tinted inner pane, crisp 1px specular top light edge on both pane and `Z-42` card, frosted elevated Theme Popover with soft drop shadow. | **FIXED** |
| Pervasive sub-4.5:1 muted labels & headers (Dark + Light) | All 18 PNGs — dark secondary/tertiary ink, card field keys (`Key`, `Access`, `Done`, `Next`, `From`), table headers, and Pure Light secondary ink + sidebar dots are visibly brighter/deeper and comfortably legible. | **FIXED** |
| Ember & Steel filled-button contrast failures | `accent-ember.png` deepened to rich burnt-terracotta with bright white label & subtitle; `accent-cobalt.png` crisp & high-contrast; `theme-light.png` Steel deepened cleanly. Dark-mode Steel (`inbox-dark.png`, `agents-connect.png`) improved significantly (minor nit noted below). | **FIXED** *(minor Steel nit)* |
| `wiki-facts.png` missing struck-through superseded facts | `wiki-facts.png` scrolls cleanly to reveal all 4 current facts + both superseded facts (`~~Launch on January 16~~ · Superseded Dec 18`, `~~Support PayPal at launch~~ · Superseded Dec 15`) with razor-sharp centered strikethroughs and clean contrast, plus `Linked from`. | **FIXED** |
| Wiki Mermaid diagram oversized box & ~9–10px text | `wiki-payments.png` — tighter diagram container, scaled ~12–13px white node labels, crisp arrowheads, dark-pill `valid`/`invalid` edge labels, `[Diagram \| Source]` toggle; all 4 current facts now fit on the initial fold. | **FIXED** |
| Permanent read-mode `"Type [[ to link a page."` hint | `wiki-payments.png` — removed; replaced by `"Based on 4 current facts · Linked to timeline"`. | **FIXED** |
| `palette-1.png` bottom row clipped against modal border | `palette-1.png` — clean ~12px bottom padding below `Go to Views [G] [V]`. | **FIXED** |
| Bottom-left agent pill status dot collisions | All 18 PNGs — badges (`cx`, `mi`, `he`) separated cleanly with zero dot-to-neighbor overlap (tiny vertical clearance nit remains). | **FIXED** |
| Sidebar shortcut mismatch (`Ctrl K` vs `⇧V`) | All 18 PNGs — unified to `Ctrl K` + `Shift V`. | **FIXED** |
| `projects-overview.png` table misaligned from top bar | `projects-overview.png` — table now aligns flush-left directly beneath `Projects`, spanning full width cleanly. | **FIXED** |
| `projects-roadmap.png` left-flipped `Mobile app` label & rough `Infra` seam | `projects-roadmap.png` — unified 3-column table (`Project` \| `Health` \| `Next milestone`) + clean timeline; `Infra` shows inset diamond + crisp solid overdue connector to the `Dec 27` Today line; zero `Dec 27`/`Jan` crowding. | **FIXED** |
| Missing `↵` keycap & dim `Access` selector on Inbox card | `inbox-dark.png`, `script-enter-releases-z42.png` — primary CTA shows `[1]`, dynamic `"Release with key for 8 h"`, and `[↵]`; `Access` pills (`15 m..24 h`) are bright, tactile, and clearly interactive. | **FIXED** |
| Unstyled adjacent actions in Vault, Agents, Wiki & Toast | `vault-dark.png` (`[Grant machine access] \| [Revoke]`), `agents-connect.png` (`[Revoke]`), `wiki-payments.png` (`[History]`, `[3 backlinks]`), `script-enter-releases-z42.png` (`[Open Vault]`) — all styled as crisp ghost pill buttons. | **FIXED** |
| `board-dark.png` mid-word truncation (`uploader o...`) | `board-dark.png` (`Z-62`) — clean word-boundary ellipsis (`so support...`). | **FIXED** |

---

## `ui-rebalance-gate` Cold Read (Per Screen — Round 2)

| Screen | PNG(s) | Filled Buttons | Cold Read: What is this page for? | Gate Result |
|---|---|---:|---|---|
| **Inbox** | `inbox-dark.png`, `script-enter-releases-z42.png` | 1 | Unblock agents/teammates waiting on your decision, one focused card at a time. | **PASS** — Crisp hierarchy, dynamic lease CTA (`Release with key for 8 h`), explicit `[1]` + `[↵]`, tactile duration pills, and ghost-pill `[Open Vault]` toast. |
| **Issues (List)** | `issues-dark.png` | 0 | Scan, filter, and triage all issues grouped by workflow state. | **PASS** — Razor-sharp column alignment, clear status glyphs, crisp `[Approve]` ghost pills on agent drafts. |
| **Issues (Board)** | `board-dark.png` | 0 | Spatial Kanban view across workflow states with collapsed `Done` rail. | **PASS** — Cleanest Kanban spacing; word-boundary truncation on `Z-62`; calm dashed Draft cards. |
| **Projects (Overview)** | `projects-overview.png` | 0 | Compare project health, issue progress, next milestone, lead, and target date. | **PASS** — Flush-left alignment restored; crisp circular progress arcs and overdue target highlight. |
| **Projects (Roadmap)** | `projects-roadmap.png` | 0 | Track project schedules, milestones, and overdue slips against today (`Dec 27`). | **PASS** — Effortless left-to-right rhythm; clear milestone legend; clean `Infra` overdue bar to `Dec 27`. |
| **Wiki & Memory** | `wiki-payments.png`, `wiki-facts.png` | 0 | Read compiled team truth, architecture flow, open issues, and verifiable/superseded facts. | **PASS** — Legible Mermaid diagram, zero editor leakage, crisp struck-through superseded facts with provenance, clear `[History]` / `[3 backlinks]` pills. |
| **Agents** | `agents-connect.png` | 1 | Connect external coding agents via one prompt and monitor or revoke active agents. | **PASS** — Single-click `[Copy connect prompt]` CTA + clean bordered `[Revoke]` ghost buttons. |
| **Vault** | `vault-dark.png` | 0 | Audit active temporary secret leases and manage stored key collections. | **PASS** — High-stakes actions clearly separated (`[Grant machine access] \| [Revoke]`) with crisp `[+ Add key]` ghost CTA. |
| **Theme & Accents** | `theme-light.png`, `theme-black.png`, `theme-glass.png`, `theme-popover-glass.png`, `accent-ember.png`, `accent-cobalt.png` | 1 | Preview and switch across 4 distinct surfaces and 5 accents cleanly. | **PASS** — Unobstructed full-view shots confirm every theme and accent works without collision or contrast collapse. |
| **Command Palette** | `palette-1.png` | 0 | Jump directly to waiting blockers or trigger workspace commands via keyboard. | **PASS** — Generous bottom padding, clean `[↵] Open` row cue, crisp aligned shortcut keycaps. |
| **Quick Peek** | `peek-dark.png` | 0 | Rapidly inspect an issue's handoff context and latest note via Spacebar. | **PASS** — Legible metadata keys, warm-highlighted secret name, crisp `[Open ↵]` primary modal action. |

---

## Detailed Critique by Rubric Dimension

### 1. Linear-Grade Craft & Quietness — `9.2 / 10` (+1.4)
- Every core desktop craft surface now reads like a real, shipping Linear-caliber native app: hairline borders, quiet 1.5px iconography, crisp dotted `ZACK` wordmark (in both light and dark ink), tight tabular rhythms in Issues/Projects/Agents/Vault, and zero decorative noise.
- `projects-roadmap.png` and `projects-overview.png` made an enormous craft leap: flush-left headers, balanced milestone columns, crisp `Dec 27` Today line, and clean solid overdue extension on `Infra`.
- `palette-1.png` and `peek-dark.png` feel genuinely native and optically balanced down to padding and keycap sizing.

### 2. First-Glance Clarity (`ui-rebalance-gate` Cold Read) — `9.4 / 10` (+1.1)
- Zero screens fail the cold-read test. Every screen communicates its single purpose in <1 second, keeps ≤1 filled CTA, and surfaces no unrequested AI banners, wizards, or chrome.
- `wiki-payments.png` + `wiki-facts.png` now prove the compiled-memory story visually: concise rules, crisp diagram, linked live issues, 4 bright current facts, and 2 clearly struck-through superseded facts with superseding dates and original sources.
- Interactive controls (`[Grant machine access]`, `[Revoke]`, `[History]`, `[3 backlinks]`, `[Open Vault]`, `[Approve]`) are now visually distinct from static table/header text everywhere.

### 3. Theme & Accent Cohesion — `9.0 / 10` (+2.6)
- **Subtle Glass (`theme-glass.png`, `theme-popover-glass.png`)** now genuinely delivers `VISION.md`'s material contract: a deep graphite outer ground visible along the frame margin, a cool-slate tinted main pane and card surface, a crisp 1px specular light hairline across the top edge of both the pane and the `Z-42` decision card, and a frosted, softly shadowed Theme Popover that reads unmistakably as elevated glass.
- **Pure Light (`theme-light.png`)** is crisp, airy, and high-contrast without harshness; **True Black (`theme-black.png`)** achieves authentic `#000000` OLED depth while keeping selected list rows and the centered card clearly separated.
- **Ember (`accent-ember.png`)** and **Cobalt (`accent-cobalt.png`)** both feel cohesive and deliberate; deepening Ember to burnt terracotta visually differentiates the primary CTA from the brighter orange `Needs you` notification ring/badge.

### 4. Contrast, Readability & Typography — `8.9 / 10` (+2.3)
- Widespread dark-mode and light-mode contrast regressions from Round 1 are resolved: column headers, metadata keys (`Key`, `Access`, `Done`, `Next`, `From`), secondary subtitles, `Access` duration chips, Pure Light secondary copy/dots, and Mermaid diagram nodes/edges are all sharp and effortless to scan.
- **Struck-through superseded facts (`wiki-facts.png`)** are clearly visible, properly aligned across character x-height, and cleanly readable (~5:1) while naturally receding behind current white facts.
- **Why 8.9 instead of 9.3:** On dark themes (`inbox-dark.png`, `agents-connect.png`, `theme-glass.png`), the Steel filled CTA (`~#557194`) is slightly lighter than Pure Light's deeper Steel (`~#4c6688`), placing the right-side subtitle (`codex-hetzner starts now`) near the 4.5:1 threshold; additionally, the muted tan `At risk` text in `projects-roadmap.png` is slightly softer than `projects-overview.png`'s white `• At risk`.

### 5. Zero-Friction Ergonomics — `9.4 / 10` (+1.4)
- **<10s Stripe handoff release (`inbox-dark.png` → `script-enter-releases-z42.png`):** Best-in-class. The primary button now tells you the exact duration (`Release with key for 8 h`), displays both `[1]` and `[↵]`, updates Inbox count (`4 → 3`), Handled (`4 → 5`), and footer agent presence (`3 waiting · 2 active → 2 waiting · 3 active`) in one keystroke, and offers an obvious `[Open Vault]` pill in the toast.
- **<30s Agent connect (`agents-connect.png`) & Vault lease control (`vault-dark.png`):** Single-click `[Copy connect prompt]` and cleanly separated `[Grant machine access] | [Revoke]` ghost buttons eliminate hesitation and accidental destructive clicks.
- Unified `Ctrl K` + `Shift V` shortcuts and keyboard hints across Inbox, Command Palette, and Quick Peek make the entire desktop app keyboard-first without clutter.

---

## Remaining Optional Micro-Polish Items (If Doing a Round 3)

None of these block `PASS`, and all are small precision tweaks to move from `9.2` toward `9.5+`:

1. **Match dark-mode Steel CTA fill to Pure Light's deeper Steel (`inbox-dark.png`, `agents-connect.png`, `theme-glass.png`):** Darken the dark-theme Steel button fill by ~6–8% luminance (toward `~#4b6588`) so both the primary label and right-hand subtitle (`codex-hetzner starts now`) sit comfortably above 5.5:1 on every dark surface.
2. **Unify `Health` cell styling across Projects tabs (`projects-roadmap.png` vs `projects-overview.png`):** Use the same colored dot + crisp white text (`• At risk`, `• On track`, `• Off track`) in `Roadmap` as in `Overview` (or lift the tan `At risk` ink luminance slightly) for 100% visual consistency and contrast headroom.
3. **Add 2px vertical breathing room to bottom-left agent pill status dots (all 18 PNGs, especially `theme-light.png`):** The dots no longer overlap neighboring badges, but sit ~1–2px from the outer pill's bottom border; nudging the dot 1px inward or adding 2px vertical pill padding will make the geometry spotless.
4. **Separate adjacent Draft outlines in Issues List (`issues-dark.png`):** Add a `3–4px` vertical gap between consecutive dashed Draft rows (`Rotate database passwords...` and `Answer the buyer security...`) to eliminate the faint double-dashed seam between them.

---

## Final Verdict

```text
MEDIAN_SCORE: 9.2 / 10 (+1.4 vs R1 7.8 / 10)
UI_REBALANCE_GATE: PASS
```
