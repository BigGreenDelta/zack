# Zack v2 — Blinded Design Hillclimb Round 1 Critique

- **Judge:** Judge #2 — Blinded Design Hillclimb & Zero-Friction Visual Critic (Gemini 4 Neon High)
- **Protocol:** Strictly blinded visual inspection of all 17 rendered native Rune desktop PNGs in `/home/leo/zack-v2/docs/qa/rune-snaps/` (zero source code read)
- **Reference Contracts:** `design/VISION.md`, `hillclimb/SKILL.md`, `ui-rebalance-gate/SKILL.md`, `zero-friction/SKILL.md`

---

## Scorecard (Frozen Hillclimb Rubric)

| # | Dimension | Score | Primary Gap |
|---|---|---:|---|
| 1 | **Linear-Grade Craft & Quietness** | **7.8 / 10** | Strong native Linear DNA overall, but dinged by bottom-left agent pill dot collisions, clipped bottom row in `palette-1.png`, Projects Roadmap/Overview alignment & seam quirks, oversized/tiny-font Mermaid box, and `Ctrl K` vs `⇧V` symbol mismatch. |
| 2 | **First-Glance Clarity (`ui-rebalance-gate` Cold Read)** | **8.3 / 10** | Every screen cleanly honors 1 job and ≤1 filled button with zero AI slop or banners; loses points for unstyled adjacent action links in Vault/Agents/Wiki, permanent read-mode `"Type [[ to link a page."` hint, Roadmap left-flipped label, and off-screen facts in `wiki-facts.png`. |
| 3 | **Theme & Accent Cohesion** | **6.4 / 10** | Pure Light, Obsidian Dark, and True Black are cohesive; **Subtle Glass (`theme-glass.png`) fails** — reads as flat washed-out dark grey with no translucent pane depth or top specular light edge. Ember accent collides semantically with Ember status and fails button contrast. |
| 4 | **Contrast, Readability & Typography** | **6.6 / 10** | Primary ink and status glyphs are crisp, but pervasive muted labels/headers/IDs fall below `VISION.md`'s 4.5:1 floor on both dark and light themes; Steel & Ember filled-button subtitles fail contrast; Mermaid text is ~9–10px; **struck-through facts are completely missing/below-fold in `wiki-facts.png`**. |
| 5 | **Zero-Friction Ergonomics** | **8.0 / 10** | Both North Star flows (<10s Stripe handoff, <30s Agent connect) genuinely pass the AirPods test; held back by missing `↵` (Enter) cue on the primary Inbox option, dim `Access` selector affordance, and unstyled/cramped `Extend to machine` / `Revoke` / `Open Vault` actions. |

- **MEDIAN_SCORE:** **7.8 / 10** *(sorted: 6.4, 6.6, 7.8, 8.0, 8.3; mean: 7.42)*
- **UI_REBALANCE_GATE:** **NEEDS_POLISH**

---

## `ui-rebalance-gate` Cold Read (Per Screen)

| Screen | PNG(s) | Filled Buttons | Cold Read: What is this page for? | Off-job / Bolted-on / Imbalanced? |
|---|---|---:|---|---|
| **Inbox** | `inbox-dark.png`, `script-enter-releases-z42.png` | 1 | Unblock teammates/agents waiting on your decision, one at a time. | **Nothing off-job.** Very tight hierarchy; large empty canvas below card on shorter questions (`Z-38`), and `Open Vault` toast action lacks link affordance. |
| **Issues (List)** | `issues-dark.png` | 0 | Scan, filter, and triage all issues grouped by workflow state. | **Nothing off-job.** Consecutive dashed `Draft` boxes create a slightly noisy double-dashed seam. |
| **Issues (Board)** | `board-dark.png` | 0 | Spatial Kanban view of issues across states (with clever collapsed `Done` rail). | **Nothing off-job.** Cleanest screen alongside Peek; minor mid-word truncation (`uploader o...`) on `Z-62`. |
| **Projects (Overview)** | `projects-overview.png` | 0 | Compare project health, completion progress, next milestone, lead, and target date. | **Nothing off-job**, but centered table (~115px left inset) misaligns horizontally against the flush-left top bar (`Projects \| Overview`). |
| **Projects (Roadmap)** | `projects-roadmap.png` | 0 | See project schedules, overdue work, and milestones against today's line (`Dec 27`). | **Layout imbalance:** `Mobile app` flips its `Next Offline edits Jan 23` caption to the *left* of the bar while all other rows sit on the *right*; `Infra` bar/diamond/dashed-overdue seam is rough. |
| **Wiki & Memory** | `wiki-payments.png`, `wiki-facts.png` | 0 | Read compiled team truth, architecture diagram, linked open issues, and verifiable facts. | **Imbalanced vertical budget & bolted-on hint:** `"Type [[ to link a page."` is editor instruction in read mode; diagram box wastes ~45% vertical space, pushing the 4th valid fact and **both superseded struck-through facts completely below the fold** (`wiki-facts.png` is identical to `wiki-payments.png`). |
| **Agents** | `agents-connect.png` | 1 | Connect external coding agents with one prompt and inspect/revoke connected agents. | **Nothing off-job.** `Revoke` blends into table copy with zero interactive button styling. |
| **Vault** | `vault-dark.png` | 0 | Audit active temporary key leases and manage stored secret collections. | **Nothing off-job**, but `Extend to machine` and `Revoke` run together as plain unbordered text with minimal separation — risky on a credentials screen. |
| **Command Palette** | `palette-1.png` | 0 | Jump directly to waiting blockers or run workspace commands by keyboard. | **Clipping bug:** Bottom row `Go to Views [G] [V]` collides flush with the modal bottom border (0px bottom padding). |
| **Quick Peek** | `peek-dark.png` | 0 | Rapidly inspect an issue's handoff state, description, and latest note via Spacebar. | **Nothing off-job.** Standout quiet craft; minor contrast drop on metadata keys (`Done`, `Next`, `Needs`, `From`). |
| **Theme Popover** | `theme-light.png`, `theme-black.png`, `theme-glass.png` | 0 | Switch between 4 themes and 5 accents with live preview. | **Clean miniature cards**, though popover elevation/shadow disappears on `theme-black.png` and `theme-glass.png` fails glass materiality. |

---

## Detailed Critique by Rubric Dimension

### 1. Linear-Grade Craft & Quietness — `7.8 / 10`
**What works well:**
- Genuine native desktop restraint: zero decorative gradients, zero AI chat/sparkles, crisp 1.5px stroke icons, clean hairline borders, and faithful dotted `ZACK` wordmark (including clean dark-ink inversion on `theme-light.png`).
- Status glyphs (`Needs you` target ring, `Working` half-circle, `Blocked` minus ring, `Todo` empty ring, `Backlog` dashed ring, `Done` check) and `Projects Overview` circular progress arcs look flagship-grade.
- Collapsed vertical `Done` rail in `board-dark.png` is a smart, Linear-caliber space saver.

**Concrete flaws to fix:**
1. **Bottom-left agent presence pill collision (`inbox-dark.png` & all 17 PNGs, bottom-left):** The three square badges (`cx`, `mi`, `he` / `mi`, `he`, `cx`) are packed so tightly that each badge's bottom-right colored status dot overlaps the adjacent badge's border and sits nearly flush on the pill's bottom border. On `theme-light.png`, the 2-letter labels inside the ~16px squares feel cramped against the borders.
   - *Fix:* Increase badge size slightly (`18×18px` or `20×20px`), add `6px` gap between badges (or render a clean crisp 1.5px cutout ring around each dot with `4px` inter-badge spacing), and add `2px` extra vertical pill padding.
2. **Command Palette bottom clipping (`palette-1.png`, bottom of modal):** `Go to Views   [G] [V]` sits directly against the bottom rounded edge with zero bottom padding, making the list look abruptly cut off.
   - *Fix:* Add `8–10px` bottom padding inside the scrollable/inner container and a subtle footer bar or bottom fade when more commands exist below.
3. **Platform shortcut symbol inconsistency (all 17 PNGs, sidebar):** Search shows `Ctrl K` (text modifier) while Theme shows `⇧V` (macOS symbol glyph).
   - *Fix:* Standardize per platform (`Ctrl K` + `Shift V` on Linux/Windows, or `⌘K` + `⇧V` on macOS).
4. **Projects Roadmap geometry & alignment (`projects-roadmap.png`, `projects-overview.png`):**
   - `projects-overview.png` indents the table ~115px from the sidebar while the top bar starts at ~20px, breaking the left vertical axis established by `issues-dark.png` and `projects-roadmap.png`.
   - In `projects-roadmap.png`, `Infra`'s rounded bar ends with a `◇` diamond touching its inner right wall and butts awkwardly against the red dashed overdue rectangle, which collides against the white `Dec 27` vertical line. `Dec 27` also crowds `Jan` at the top axis.
   - *Fix:* Align `projects-overview.png` cleanly (either full-width flush with header or consistent sub-header alignment), give `Infra`'s overdue dashed extension a clean 2px join and inset the milestone diamond by 4–6px, and keep `Mobile app`'s milestone label consistently right-aligned (or compactly overlaid) so all four rows scan along one rhythm.
5. **Consecutive `Draft` dashed borders (`issues-dark.png`, `theme-black.png`):** Two stacked full-width dashed boxes create a busy double-dashed line between `Rotate database passwords...` and `Answer the buyer security...`.
   - *Fix:* Add `4px` vertical gap between Draft rows or use a subtle left-edge dashed accent + muted row fill instead of heavy full-perimeter dashed outlines (especially stark on `theme-black.png`).

---

### 2. First-Glance Clarity (`ui-rebalance-gate` Cold Read) — `8.3 / 10`
**What works well:**
- Every screen obeys **one job, ≤1 filled button** strictly. Zero notification banners, zero onboarding modals, zero noisy badges for background events.
- `inbox-dark.png` immediately answers *who is stopped*, *why*, *what key is needed*, *what is done/next*, and *what pressing 1 does*.

**Concrete flaws to fix:**
1. **`wiki-facts.png` fails to show the facts (`wiki-facts.png` vs `wiki-payments.png`):** Both PNGs are pixel-identical. Because the Mermaid diagram container is overly tall and padded, `Timeline and facts` (`4 valid, 2 superseded`) gets cut off after the 3rd valid fact — the 4th fact and both superseded struck-through facts are completely hidden below the fold.
   - *Fix:* Reclaim ~80–100px of vertical height above `Timeline and facts` (tighter top page padding, compact diagram box height) and ensure the `wiki-facts.png` capture scrolls to reveal the full `Timeline and facts` section including superseded rows.
2. **Unstyled inline text actions (`vault-dark.png`, `agents-connect.png`, `wiki-payments.png`, `script-enter-releases-z42.png`):**
   - In `vault-dark.png`, `Extend to machine` and `Revoke` sit 12px apart in identical muted grey text — visually indistinguishable from table data and prone to misclicks.
   - In `agents-connect.png`, `Revoke` looks like plain table text.
   - In `wiki-payments.png` top-right, `Edited by claude-macbook, 3h ago   History   3 backlinks` mixes static metadata and clickable controls without visual differentiation.
   - *Fix:* Give interactive row/header actions subtle ghost-button pills or crisp hover-ready borders/separators (`Extend to machine` as a quiet ghost button, `Revoke` with clear horizontal separation and hover-ember affordance).
3. **Read-mode editor hint (`wiki-payments.png`, under `Payments` title):** `"Type [[ to link a page."` appears as permanent copy on a read view.
   - *Fix:* Show `"Compiled truth from 4 valid facts"` cleanly on read; reveal `"Type [[ to link a page"` only when editing.

---

### 3. Theme & Accent Cohesion — `6.4 / 10`
**What works well:**
- **Pure Light (`theme-light.png`):** Crisp pure-white canvas, subtle cool-grey sidebar, proper dark-ink `ZACK` wordmark, clean visual hierarchy.
- **Obsidian Dark (`inbox-dark.png`, `issues-dark.png`):** Rich, restrained dark charcoal that feels genuinely Linear-grade.
- **True Black (`theme-black.png`):** Authentic `#000000` OLED surface with clean hairlines.
- **Theme Popover miniature thumbnails:** Instantly readable, keyboard-numbered (`1`–`4`), and smartly paired with the 5 accent dots.

**Concrete flaws to fix:**
1. **MAJOR — Subtle Glass (`theme-glass.png`) reads as flat dark grey, NOT glass:**
   - `VISION.md` specifies: *"Glass is a material on the same frame: a graphite ground, one tinted pane, one line of light on the top edge."*
   - In `theme-glass.png`, both the sidebar (`~#1a1e24`) and main canvas (`~#1d2128`) are flat, opaque, washed-out slate grey. There is no darker graphite base ground behind a translucent tinted inner pane, no crisp luminous top-edge highlight ("one line of light on the top edge"), and even the floating Theme Popover is flat opaque grey with no translucent frost or elevation shadow.
   - *Fix:* Separate the outer window frame/sidebar onto a deeper graphite ground (`~#111318`) with a subtly translucent, cool-tinted elevated main pane (`rgba(28, 33, 42, 0.78)` over a subtle graphite surface gradient/vignette), render a crisp 1px specular top-edge highlight (`rgba(255, 255, 255, 0.14)` across the top inner edge of the main pane and cards), and give the Theme Popover + Command Palette true translucent frosted fills + soft dark elevation shadows so Subtle Glass unmistakably feels like optical glass rather than lifted grey.
2. **Ember accent semantic collision & low contrast (`accent-ember.png`, Inbox primary button):**
   - When Ember accent is selected, the primary CTA (`1 Release with key`) becomes the exact same orange hue as the Ember "Needs you" blocker badges (`4` on Inbox, `Z-42` ring), blurring "action you press" with "blocker alert." Worse, white text + translucent right subtitle on that orange fill fails WCAG AA 4.5:1.
   - *Fix:* Tune Ember accent fill darker/richer (e.g. `#b84014` for white text ≥ 4.8:1, or use dark ink `#111` on warm ember) and brighten the right-hand subtitle opacity so contrast never drops below 4.5:1.
3. **True Black elevation & row selection (`theme-black.png`):**
   - The active row highlight on `Z-42` is barely discernible against `#000000`, and the Theme Popover's dark border blends into the black background without a subtle outer hairline/elevation cue.
   - *Fix:* Raise selected-row surface on True Black to `#111318` and add a crisp `1px solid rgba(255,255,255,0.12)` popover border.

---

### 4. Contrast, Readability & Typography — `6.6 / 10`
**`VISION.md` hard bar:** *"Every text at 4.5:1 or better."* Multiple surfaces currently fail this bar:

1. **Pervasive sub-4.5:1 muted text on dark themes (`inbox-dark.png`, `issues-dark.png`, `projects-overview.png`, `projects-roadmap.png`, `agents-connect.png`, `vault-dark.png`, `peek-dark.png`, `wiki-payments.png`):**
   - Table column headers (`Agent`, `State`, `Machine`, `Wake`, `Access`, `Key`, `Where`, `Ends in`, `Project`, `Health`, `Progress`, `Next milestone`, `Lead`, `Target`) appear around `#606570` on `#0d0e11` (~3.2:1).
   - Card field labels (`Key`, `Access`, `Done`, `Next`, `From`), secondary descriptions (`Payments, value stays in the vault`, `then it ends by itself`, `It stops again at the live test`, `Fixtures only, no live events`, `Unblocks Z-44, Z-46`, `by hermes-fra`, `by claude-macbook`, `MacBook Pro`, `hetzner-01, waiting`), and `Timeline and facts` sources (`PR #316`, `Meeting, Dec 18`) sit around ~3.3–3.9:1.
   - *Fix:* Raise the dark-theme muted/tertiary text token to at least `#8b909c` on `#0d0e11` (≥ 5.5:1) and `#9499a6` on card surfaces `#15171c` (≥ 5.2:1), keeping visual hierarchy through font weight/size rather than dropping luminance below 4.5:1.
2. **Filled button contrast on Steel (`inbox-dark.png`, `script-enter-releases-z42.png`, `agents-connect.png`) and Ember (`accent-ember.png`):**
   - Steel fill (`~#607896`) with white text (`Release with key`, `Copy connect prompt`) hovers right around ~4.1–4.3:1, and the dimmed right-side subtitle (`codex-hetzner starts now`, `1,284 contacts updated`) + `[1]` keycap drop below 4.0:1.
   - Ember fill (`~#d9551e`) with white text is ~3.7:1, and its dimmed right subtitle is ~2.9:1.
   - *Fix:* Darken Steel accent fill slightly (`~#46648c`, ≥ 5.8:1 with `#ffffff`) or lighten Steel fill + switch button ink to `#0d0e11`; keep the right-side outcome caption at `rgba(255,255,255,0.88)` instead of ~0.65. Apply the same 4.5:1 floor to Ember and Cobalt right-hand captions.
3. **Pure Light muted tokens (`theme-light.png`):**
   - Issue IDs (`Z-42`, `Z-38`), timestamps (`4m`, `22m`), `by hermes-fra`, inactive tabs (`Active`, `Agent drafts`), and the `Checkout` sand status dot in the sidebar are too pale on white/off-white (~3.0–3.5:1).
   - *Fix:* Darken light-theme secondary text token to `#575d68` (≥ 6.4:1 on `#ffffff`) and deepen the Pure Light `At risk` sand dot for clear visibility on `#f7f8fa`.
4. **Mermaid diagram legibility (`wiki-payments.png`):**
   - Node text (`Checkout`, `Stripe`, `Check signature`, `Store event`, `Ledger`, `Reject`) renders at ~10px; edge labels (`valid`, `invalid`) render at ~9px in dim grey; arrowheads are microscopic (~2px).
   - *Fix:* Increase diagram scale by ~1.3× (`12–13px` node labels, `11px` crisp edge labels at ≥ 5:1, larger 6px arrowheads) and center the diagram neatly inside a tighter container.
5. **Struck-through facts unverified (`wiki-facts.png`):**
   - Because `wiki-facts.png` does not show the 2 superseded facts, strikethrough styling and contrast cannot pass Round 1 QA.

---

### 5. Zero-Friction Ergonomics — `8.0 / 10`
**North Star Journey Verification:**
- **<10s Stripe handoff release (`inbox-dark.png` → `script-enter-releases-z42.png`):** **Verified PASS on workflow design.** Opening directly onto `Z-42` with `8 h` pre-selected, Done/Next context visible without scrolling, and 1-key progression straight to `Z-38` (with live badge decrement `4 → 3`, agent counter update `3 waiting · 2 active → 2 waiting · 3 active`, and instant toast) is genuinely best-in-class.
- **<30s Agent connect (`agents-connect.png`):** **Verified PASS.** Single `"Copy connect prompt"` CTA at the top of Agents with zero wizard steps or token boilerplate.

**Remaining friction to cut in Round 2:**
1. **Missing `↵` (Enter) cue on recommended Inbox option (`inbox-dark.png`, `script-enter-releases-z42.png`):** The primary filled row displays `[1]` on the left, but gives no visual sign that pressing `Enter` immediately executes it. First-time users scanning for the confirm key have to guess between `1` and `Enter`.
   - *Fix:* Show a crisp `↵` badge alongside `1` (or at the right edge of the recommended button, e.g. `codex-hetzner starts now  ↵`).
2. **`Access` duration selector looks semi-static (`inbox-dark.png`):** `15 m  30 m  1 h  [8 h]  24 h` sits in a dark low-contrast box where unselected durations look nearly disabled.
   - *Fix:* Increase text contrast on unselected durations and add a crisp hairline border/pill highlight on the active `8 h` chip so users immediately know they can adjust lease length in one click.
3. **Toast `Open Vault` affordance (`script-enter-releases-z42.png`, bottom-right):** Plain muted text beside the confirmation sentence; doesn't read clearly as a clickable action.
   - *Fix:* Style `Open Vault` as a subtle outlined pill or high-contrast accented link with a subtle vertical divider from the status text.
4. **High-stakes Vault/Agents action clarity (`vault-dark.png`, `agents-connect.png`):** Separate `Extend to machine` and `Revoke` into distinct quiet button targets (with `20px` gap or separate subtle pills) so users never accidentally click `Revoke` when trying to extend access.

---

## Final Verdict & Round 2 Priorities

```text
MEDIAN_SCORE: 7.8 / 10
UI_REBALANCE_GATE: NEEDS_POLISH
```

### Top 5 Prioritized Visual Fixes for Round 2
1. **Rebuild Subtle Glass (`theme-glass.png`) into genuine translucent glass materiality:** Separate a deeper graphite outer ground from a subtly tinted translucent inner pane, add the crisp 1px top-edge specular light hairline (`VISION.md`), and give the Theme Popover/Command Palette frosted depth + real shadows (fixing True Black popover separation at the same time).
2. **Raise all muted text, table headers, and Steel/Ember filled buttons to ≥ 4.5:1 WCAG AA (all 17 PNGs):** Lift dark-theme tertiary ink to `≥ #8b909c` and light-theme secondary ink to `≤ #575d68`; deepen Pure Light's `At risk` sand dot; retune Steel & Ember filled-button backgrounds + brighten their right-hand subtitles and `[1]` keycaps so every label passes 4.5:1 cleanly.
3. **Fix Wiki Mermaid diagram legibility & `wiki-facts.png` visibility (`wiki-payments.png`, `wiki-facts.png`):** Scale up diagram typography (`12–13px` nodes, `11px` edge labels, visible arrowheads), tighten excessive diagram box padding, remove read-mode `"Type [[ to link a page."`, and scroll/fit `wiki-facts.png` so all valid and **struck-through superseded facts** render visibly and pass contrast QA.
4. **Fix pixel-level clipping & alignment bugs (`palette-1.png`, `inbox-dark.png` sidebar pill, `projects-roadmap.png`, `projects-overview.png`):** Add `8–10px` bottom padding to `palette-1.png` (`Go to Views` clipped); add spacing/cutout rings to the bottom-left agent pill badges (`cx`, `mi`, `he`) so status dots never collide; unify `Ctrl K` / `⇧V` modifier notation; align `projects-overview.png` table edge with header and fix `projects-roadmap.png`'s left-flipped `Mobile app` label + `Infra` overdue dashed seam.
5. **Sharpen zero-friction action affordances (`inbox-dark.png`, `script-enter-releases-z42.png`, `vault-dark.png`, `agents-connect.png`):** Add an explicit `↵` Enter cue to the Inbox primary filled option, brighten `Access` duration pills (`15 m..24 h`), style `Open Vault` in the release toast as a distinct interactive action, and separate `Extend to machine` / `Revoke` into clear quiet button targets.
