# Zack v2 — Phase 0 Cold-Read UI Rebalance Gate & Cross-Family Architecture Sanity Check

- **Reviewer:** Independent Cross-Family Reviewer & Cold-Read Judge (Gemini 4 Neon High)
- **Date:** 2026-12-27
- **Artifacts Reviewed:**
  - Design prototype (rendered cold via headless Chromium): [`approved.html`](/home/leo/zack-v2/design/approved.html)
  - Captured screenshots: [`/home/leo/zack-v2/docs/qa/design-cold-read/`](/home/leo/zack-v2/docs/qa/design-cold-read/) (9 PNGs, 2× DPR)
  - Specs & Research: [`ARCHITECTURE.md`](/home/leo/zack-v2/docs/ARCHITECTURE.md), [`API_CONTRACT.md`](/home/leo/zack-v2/docs/API_CONTRACT.md), [`CONNECTOR_SPEC.md`](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md), [`VISION.md`](/home/leo/zack-v2/design/VISION.md), [`DESIGN_SYSTEM.md`](/home/leo/zack-v2/design/DESIGN_SYSTEM.md), [`memory-linear-migration.md`](/home/leo/zack-v2/docs/research/memory-linear-migration.md)

---

## Executive Verdict

- **`UI_REBALANCE_GATE: NEEDS_POLISH`**
  - Desktop Inbox, Issues List, Wiki & Memory, and Agents & Vault achieve genuine Linear-grade restraint (strictly 0–1 filled CTA per screen, zero decorative clutter, `<5 s` Stripe handoff release, `<15 s` agent connect copy).
  - Four concrete visual/cold-read defects prevent a clean `PASS`: (1) **Mobile bottom bar** has 7 unlabeled icon-only tabs ("labels people would have to guess"), (2) **Issues Board at 1440×900** clips the 5th column (`Backlog`) mid-word with no scroll affordance (`scrollW: 1648` vs `clientW: 1210`), (3) **Projects Roadmap** has unlabeled milestone diamonds and dual unexplained dots per project, and (4) **Subtle Glass** is visually nearly indistinguishable from Obsidian Dark.
- **Architecture & Spec Sanity Verdict: 4 P0 Blockers, 4 P1 Gaps/Traps, 2 P2 Polish Items**
  - The most urgent P0 contract contradictions are: **(P0-1)** Vault lease durations (`1 h / 8 h / 24 h` in UI vs `15 | 30 | 60` min in `API_CONTRACT.md`), **(P0-2)** no atomic operation for the hero 1-click "Release handoff + grant key" card, **(P0-3)** UI actions missing or forbidden in the 55-op contract (Inbox Snooze, Done→Blocked, Undo on key grant/revoke, `Add key` private channel, Agent revoke/connect code, Project `lead`/`target_date`/`goal`/`start_date`, `Agent drafts` filter & draft `Z-` numbers), and **(P0-4)** v1 migration/cutover traps (`zk_` tokens, `removed_login`, `file` blobs missing from the 40-table lock, `pgvector` hard startup check vs unverified prod Postgres, and v1 `tag || ct` AES-GCM byte order).

---

## Part 1: Cold-Read `ui-rebalance-gate` Critique

All 9 PNGs were rendered in headless Chromium (`deviceScaleFactor: 2`) and inspected visually **prior to reading any HTML, CSS, JS, or spec documents** to preserve a strict first-time cold read.

### 1.1 Zero-Friction Cold-User Journeys (Measured in Chromium)

| Cold Journey | Target | Observed Result | Cold Assessment |
|---|---|---|---|
| **Release Stripe handoff (`Z-42`)** | `< 10 s` | **1 click or 1 keystroke (`1`) (~3–5 s cold)** | **PASS.** App opens directly onto `Z-42` with `8 h` pre-selected, clear `claude-macbook → codex-hetzner` handoff context, `STRIPE_RESTRICTED_KEY` ("value stays in the vault"), Done/Next proof, and a single filled CTA (`1 Release with key · codex-hetzner starts now`). Clicking immediately advances to `Z-38`, decrements Inbox `4 → 3`, and shows toast `"Released. codex-hetzner is working on Z-42. [Undo Z]"`. |
| **Connect a new agent** | `< 30 s` | **2 clicks (~10–15 s including paste)** | **PASS.** Click `Agents & Vault` in lower-left dock → top card immediately presents `"Paste one prompt into Claude Code, Codex, OpenCode or Hermes. It connects itself."` with a single filled CTA (`Copy connect prompt`). Zero form fields, zero API key copying. |
| **Mobile cold triage (`390×844`)** | `< 15 s` | **2 taps, but navigation is cryptic** | **PARTIAL.** Tapping row 1 opens the full `Z-42` decision card cleanly with zero horizontal overflow (`390/390`, options stack to 68 px height cleanly). However, finding `Agents & Vault`, `Projects`, or `Theme` from the 7 unlabeled bottom icons fails the cold-read guessability test. |

### 1.2 Screen-by-Screen Cold-Read Scorecard (1–10)

| Screen | Screenshots Inspected | #1 Job Clear? | Strictly ≤1 Filled Button? | Visual Craft / Quietness | First-Glance Clarity | Contrast & Readability | Zero-Friction Flow | Theme Cohesion | Overall |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| **1. Inbox (Desktop)** | [`inbox-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-light-1440.png), [`inbox-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-dark-1440.png), [`inbox-glass-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-glass-1440.png) | Yes — unblock `Z-42` | Yes (1: `Release with key`) | 9.5 | 9.5 | 8.5 | 9.5 | 7.5 | **8.9** |
| **2. Issues (List & Board)** | [`issues-list-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/issues-list-dark-1440.png), [`issues-board-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/issues-board-dark-1440.png) | Yes — triage work by state | Yes (0 filled) | 8.5 | 8.5 | 9.0 | 8.0 | 9.0 | **8.6** |
| **3. Projects (Roadmap)** | [`projects-roadmap-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/projects-roadmap-dark-1440.png) | Partially — timeline lacks labels | Yes (0 filled) | 8.0 | 5.5 | 8.5 | 6.5 | 9.0 | **7.5** |
| **4. Wiki & Memory** | [`wiki-memory-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/wiki-memory-light-1440.png) | Yes — read compiled truth & facts | Yes (0 filled) | 9.5 | 9.0 | 9.5 | 8.5 | 9.5 | **9.2** |
| **5. Agents & Vault** | [`agents-vault-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/agents-vault-dark-1440.png) | Yes — see fleet & connect agent | Yes (1: `Copy connect prompt`) | 9.0 | 9.0 | 8.5 | 9.5 | 9.0 | **9.0** |
| **6. Mobile Inbox (390px)** | [`mobile-inbox-390.png`](/home/leo/zack-v2/docs/qa/design-cold-read/mobile-inbox-390.png) | Partially — list clear, nav opaque | Yes (0 filled) | 7.5 | 6.5 | 8.5 | 7.0 | 8.5 | **7.6** |

### 1.3 `ui-rebalance-gate` Per-Screen Cold-Read Audit

Per `ui-rebalance-gate` (baseline: first approved state, no prior version on record):
> *"What is this page for? What on it does not serve that, or looks bolted on, and why?"*

1. **Inbox (Light / Dark / Glass):**
   - *Judge's words:* "This page is for reviewing open questions/handoffs blocking teammates and agents and approving one action immediately. Nothing looks bolted on. The only subtle noise is the overlapping dot cluster in the bottom-left presence pill (`cx mi he`) and the near-identical look of Subtle Glass vs Obsidian Dark."
   - *Counts:* First content starts at top; 1 filled button; zero marketing banners. **Pass on Desktop Light/Dark; Polish on Glass & presence pill.**
2. **Issues (List & Board):**
   - *Judge's words:* "This page is for scanning and triaging all issues by status. On List, the plain-text `Approve` on dashed draft rows (`Z-51`, `Z-60`) collides visually with the tag/PR column and looks inconsistent. On Board at 1440×900, the 5th column (`Backlog`) is clipped off the right edge mid-word (`Approve keys v...`) with no scrollbar or fade cue, and draft cards lose their `Approve` affordance."
   - *Counts:* **FAIL** on `ui-rebalance-gate` §2 (*"Groups that fit before: none wraps, scrolls or truncates"* — Board clips column 5 at standard 1440px desktop width).
3. **Projects (Roadmap):**
   - *Judge's words:* "This page is supposed to show project schedules and milestones across Nov–Mar, but nothing is labeled: the milestone diamonds (`◇`, `◆`) have no names or dates, each project shows two different colored dots (`Checkout` has blue on left and tan on right; `Infra` has grey on left and red on right) with no explanation, and the overdue `Infra` bar ends before `Dec 27` with zero text cue."
   - *Counts:* Calm and minimal, but **FAIL** on cold-read clarity (*"labels people would have to guess"*).
4. **Wiki & Memory (Light):**
   - *Judge's words:* "This page is for reading living project truth compiled from timestamped facts, with an inline architecture flow and live linked issues. Nothing looks bolted on — it is the cleanest screen in the set. Minor friction: `Payments` appears 3 times in the top-left (topbar, tree, H1), and although the subtitle says `Type [[ to link a page`, there is no visible Edit/Save/Backlinks affordance above the fold."
   - *Counts:* **PASS.**
5. **Agents & Vault (Dark):**
   - *Judge's words:* "This page is for inspecting connected agents and connecting a new one. The top `Connect an agent` box takes ~110 px above a populated 6-agent table — quiet enough not to feel like marketing slop, and directly serves the <30 s connect job. Plain muted `Revoke` links on every row lack visual separation from metadata and look easy to mis-click (good that it asks once in place)."
   - *Counts:* **PASS (with minor polish).**
6. **Mobile Inbox (`390×844`):**
   - *Judge's words:* "This screen is a mobile triage list, but it has no top bar/brand/new-issue button, row 1 looks already selected without a disclosure chevron, and the bottom bar crams **7 unlabeled icons** (`Search`, `Inbox`, `Person`, `Layers`, `Cube`, `Book`, `Key`) where a first-time user has to guess 5 of the 7 destinations and cannot find Theme or Views."
   - *Counts:* **FAIL** on `ui-rebalance-gate` §4 (*"Never pay with ... labels people would have to guess"*).

### 1.4 Concrete Visual, Layout, Contrast & German-Text Defects (Prioritized for `claude_santi_morelli` in Rune)

| Priority | Screenshot | Exact Element | Defect & Evidence | Concrete Fix for Rune |
|---|---|---|---|---|
| **P0** | [`mobile-inbox-390.png`](/home/leo/zack-v2/docs/qa/design-cold-read/mobile-inbox-390.png) | Bottom navigation bar (7 icon-only items) | 7 unlabeled icons (`Search`, `Inbox`, `My Issues`, `All Issues`, `Projects`, `Wiki`, `Agents`) force cold users to guess destinations; Theme and New Issue `+` are hidden/missing. | Reduce mobile tab bar to **4–5 labeled tabs** (`Inbox`, `Issues`, `Projects`, `Wiki`, `More/Agents`) with 10–11 pt captions, and add a compact 44 pt top bar with `Inbox`, Search (`🔍`), and New Issue (`+`). Add a subtle `›` chevron on mobile list rows and remove the desktop pre-selected grey fill when no detail pane is visible. |
| **P0** | [`issues-board-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/issues-board-dark-1440.png) | 5th Kanban column (`Backlog 2`) & Draft cards (`Z-51`, `Z-60`) | At 1440×900, `board.scrollWidth = 1648 > clientWidth = 1210`; `Backlog` cards (`Z-57 Approve keys v...`, `Z-62 Keep the origin...`) are sliced mid-word with no scroll affordance. Draft cards also lose the `Approve` action present in List view. | Either fit 5 columns cleanly at 1440px (`minmax(220px, 1fr)` with 12 px gaps = ~1180 px, zero clipping) or render a subtle right-edge fade + visible slim horizontal scrollbar; restore a quiet `Approve` action pill on draft cards in Board view. |
| **P1** | [`projects-roadmap-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/projects-roadmap-dark-1440.png) | Timeline bars, milestone diamonds (`◇`/`◆`), dual dots | Diamonds have no inline labels/tooltips-at-rest; each project has two dots (left project bead + right health dot) with no legend; `Infra` ends before `Dec 27` without an `"Overdue"` or `"Dec 19"` cue; bottom 65% is empty void. | Show compact muted labels beside key milestones (or next milestone name + date on the right of each bar, e.g., `Webhooks verified · Dec 30`), replace the second tiny dot on Roadmap rows with the short health word (`At risk`, `Off track`) or keep health column explicit, and add `+ New project` in the Projects header. |
| **P1** | [`inbox-glass-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-glass-1440.png) vs [`inbox-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-dark-1440.png) | Subtle Glass canvas, panel & card specular edge | Visually almost identical to Obsidian Dark; the top-edge 1 pt specular light line and `#2B313A → #171A20` gradient ground barely read, making Glass feel like a duplicate dark theme. | Raise the graphite ambient contrast slightly in Rune (`#323945 → #181C23` ground with a visibly translucent `panel` tint and crisp 1 pt top highlight at `white @ 0.22–0.38`) while keeping text contrast ≥ 4.5:1. |
| **P1** | [`inbox-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-light-1440.png), [`inbox-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-dark-1440.png) | Bottom-left presence pill (`cx mi he 3 waiting, 2 working`) | The tiny 8 pt status dots on the stacked `cx`, `mi`, `he` badges overlap the neighboring badges, creating visual clutter; zero horizontal breathing room for German copy (`"3 warten, 2 arbeiten"`). | Space the 3 mini badges by 4 px (or put a 1.5 px canvas-colored ring around each dot and drop the negative overlap) and abbreviate cleanly for German (`"3 warten · 2 aktiv"`). |
| **P1** | [`issues-list-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/issues-list-dark-1440.png) | Top filter tabs & Draft row `Approve` action | (1) `All Issues` (title) and `All` (tab) blur together; in German (`Alle Aufgaben | Alle | Aktiv | Agenten-Entwürfe | Checkout, Agenten | Hoch & dringend`), this bar will collide with `Filter | List | Board` at ≤1280px. (2) Plain text `Approve` on `Z-51`/`Z-60` sits in the tag/PR lane and looks like a label. | Add a 1 pt vertical divider after the view title and allow saved-view tabs to overflow into a `More` menu on narrow widths. Style row-level `Approve` as a subtle bordered secondary micro-button (`22 px` high, `line2` border) so it clearly reads as an action. |
| **P2** | [`inbox-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-light-1440.png), [`agents-vault-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/agents-vault-dark-1440.png) | Primary filled button (`steel.solid` `#60789C` + white text) | Measured in Chromium at **exactly `4.50:1`** across Light, Dark, and Glass — zero safety margin for font antialiasing, subpixel rendering, or macOS/Linux gamma differences in Rune. | Darken `steel.solid` by ~5% lightness (e.g., `#536B8F` → `5.5:1`) so white 13 px text clears WCAG AA comfortably across all displays and GPUs. |
| **P2** | [`inbox-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-light-1440.png) | Decision option buttons (`1 Release with key | codex-hetzner starts now`) | German strings (+30% length: `"1 Mit Schlüssel freigeben"` + `"codex-hetzner startet sofort"`, `"3 Bei claude-macbook belassen"` + `"Nur Fixtures, keine Live-Events"`) risk colliding in the middle on 1024 px desktop widths. | Enforce a 16 px minimum `gap` and wrap the consequence meta onto a second left-aligned line whenever available width drops below `460 px` (matching mobile's clean 2-line stack). |
| **P2** | [`wiki-memory-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/wiki-memory-light-1440.png) | Header breadcrumb & edit cue | `Payments` repeats 3× (topbar, active tree node, H1); no visible `Edit` or `Backlinks` cue above the fold. | Show breadcrumb `Wiki / Payments` in the topbar, and add subtle top-right `History` and `3 backlinks` jump links beside `Edited by claude-macbook, 3h ago`. |

---

## Part 2: Cross-Family Architecture & Spec Sanity Check

Below are **10 verified contradictions, spec gaps, and 6-hour-build pragmatism traps** across [`ARCHITECTURE.md`](/home/leo/zack-v2/docs/ARCHITECTURE.md), [`API_CONTRACT.md`](/home/leo/zack-v2/docs/API_CONTRACT.md), [`CONNECTOR_SPEC.md`](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md), [`DESIGN_SYSTEM.md`](/home/leo/zack-v2/design/DESIGN_SYSTEM.md), [`VISION.md`](/home/leo/zack-v2/design/VISION.md), and [`memory-linear-migration.md`](/home/leo/zack-v2/docs/research/memory-linear-migration.md).

### P0 — Hard Contract Contradictions (Will Break Build or Hero Flow)

#### 1. [P0] Vault Lease Durations Contradiction: `1 h / 8 h / 24 h` (UI) vs `15 | 30 | 60` Minutes (API & Architecture)
- **Where:** [`inbox-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-light-1440.png) & `approved.html` Vault tab (`1 h | 8 h | 24 h`, default `8 h`, active lease `2 h 14 min`) vs [`API_CONTRACT.md:144`](/home/leo/zack-v2/docs/API_CONTRACT.md#L144) (`Minutes = 15 | 30 | 60`) and [`ARCHITECTURE.md:143-147`](/home/leo/zack-v2/docs/ARCHITECTURE.md#L143-L147) (`15/30/60 minutes`).
- **Impact:** Because `VISION.md:7` states *"`approved.html` wins"*, `zack-app` sending `480` (`8 h`) or `1440` (`24 h`) to `key.request` / `key.grant` / `key.extend` will be rejected with `400 invalid_input` by `zack-proto`.
- **Fix:** Align immediately before coding `zack-proto`: either expand `Minutes = 15 | 30 | 60 | 480 | 1440` (recommended — agents working overnight need `8 h`), or change the UI segment to `15 m | 30 m | 60 m`.

#### 2. [P0] No Atomic Operation for the Hero Inbox Card ("Release Handoff + Grant Key" in 1 Click)
- **Where:** [`inbox-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-light-1440.png) (`Z-42`: single card offering `1 Release with key`, `2 Release without key`, `3 Keep it with claude-macbook`) vs [`API_CONTRACT.md:51-53,63-64,178`](/home/leo/zack-v2/docs/API_CONTRACT.md#L51-L64) and [`ARCHITECTURE.md:129,143`](/home/leo/zack-v2/docs/ARCHITECTURE.md#L129-L143).
- **Impact:** `request.handoff` has no `key_refs` / `minutes` field; `request.answer` explicitly excludes key approval (*"requires `key.grant`"*); and `apply` forbids multi-item batches containing key requests or human decisions. As specified, `Z-42` would have to split into **two separate Inbox cards** (handoff release + key batch), breaking the flagship 1-click `<10 s` workflow.
- **Fix:** Allow `request.handoff` to carry an optional `key_batch?: { refs: KeyRef[], minutes: Minutes }` (creating one linked `key_batches` row on the same card) and allow `request.answer` (or a `release_with_key` reply variant) to atomically release the handoff + approve the linked key batch in one workspace-locked transaction (while `Release without key` releases the handoff and rejects the key batch).

#### 3. [P0] Missing or Forbidden Operations Required by `DESIGN_SYSTEM.md` & `approved.html`
- **Where:** [`DESIGN_SYSTEM.md:274,280,284`](/home/leo/zack-v2/design/DESIGN_SYSTEM.md#L274-L284) vs [`API_CONTRACT.md:22-73,99,107`](/home/leo/zack-v2/docs/API_CONTRACT.md#L22-L107) and [`ARCHITECTURE.md:38,83,113`](/home/leo/zack-v2/docs/ARCHITECTURE.md#L38-L113).
- **Concrete mismatches:**
  1. **Inbox `Snooze` & `Done`:** Every Inbox card shows `Snooze H` (`1 hour / tomorrow / Monday`) and `Done E` (*"sets the issue to Blocked"*), yet the 55-op registry has **no `inbox.snooze` op**, no `snoozed_until` column on `requests`, and no `blocked` status in `Status`.
  2. **Undo on Key Release & Vault Revoke:** `approved.html` shows `Undo Z` after releasing `Z-42` with a key, and `DESIGN_SYSTEM.md:284` says *"Vault: Revoke needs one click and has Undo"*. Yet [`ARCHITECTURE.md:83`](/home/leo/zack-v2/docs/ARCHITECTURE.md#L83) explicitly forbids it: *"Security effects ... are marked `undoable=false`. Undo cannot silently restore a grant."* (`ARCHITECTURE.md` MUST win on security — remove Undo from key grants/revocations in Rune and use in-place confirmation for Revoke.)
  3. **Project DTO missing `lead`, `target_date`, `start_date`, `goal`:** `Projects → Overview`, `Roadmap`, and `Project page` display `Lead`, `Target`, `Goal`, and timeline bars, none of which exist on `projects` (table #10) or `Project` DTO (`API_CONTRACT.md:99`).
  4. **Agents screen missing `Connect prompt` minting & `Revoke agent` op:** `Agents & Vault` has `Copy connect prompt` (a 10-minute one-time code) and row-level `Revoke`, yet the 55-op registry has no `connection.revoke` / `actor.disable` op and no server-minted connect-prompt code op (CLI initiates `/oauth/device/code` instead).
  5. **Saved Views & Draft Issues mismatch:** `approved.html` defines saved views `Agent drafts` and `Checkout, agents`, and renders draft issues `Z-51` and `Z-60` with `Z-` numbers inside `All Issues`. Yet `Filter` (`API_CONTRACT.md:107`) has neither `assignee_kind: agent|human` nor `drafts`, and `ARCHITECTURE.md:113` mandates *"Unreviewed proposals have no active issue number"*. (Fix: render pending drafts with `Draft` badge instead of `Z-51`, merge `proposal.list` client-side into Issues, and add `assignee_kind?: human | agent` to `Filter`.)
  6. **Vault `Add key` in Rune vs CLI-only `key.set`:** `approved.html` Vault tab has `Add key`, while `CONNECTOR_SPEC.md:9` restricts private ops (`key.set`) to first-party bound CLI credentials. Explicitly allow first-party bound `zack-app` installations on `key.set` (using the same Ed25519 installation proof), or make `Add key` copy `zack keys set <col>/<NAME>`.

#### 4. [P0] v1 Migration & Cutover Traps (`zk_` Tokens, `removed_login`, `pgvector` Hard Check, `tag || ct` Byte Order, PG18→PG17)
- **Where:** [`ARCHITECTURE.md:19,24-66,155,190`](/home/leo/zack-v2/docs/ARCHITECTURE.md#L19-L66) vs [`memory-linear-migration.md:8-14,292-360,399`](/home/leo/zack-v2/docs/research/memory-linear-migration.md#L8-L14).
- **Concrete traps:**
  1. **`api_token` (`zk_` tokens), `removed_login`, and `file` blobs are missing from the 40-table schema:** Dropping `removed_login` lets previously removed users sign back in (security regression); omitting `api_token` breaks every existing v1 `zk_` CLI token at cutover unless explicitly announced; omitting `file` orphans Postgres-stored attachments (and `crm_contact`/`crm_interaction` remain undecided).
  2. **`pgvector` hard startup check vs unverified prod Postgres (B3):** `ARCHITECTURE.md:19` says *"Check extension versions at startup"*, but `memory-linear-migration.md:10` flags that Railway prod Postgres has NOT been checked for `pgvector` and v1 compose runs `postgres:18` (while local dev is `pg17` — a PG18 dump cannot restore into PG17!). Make `vector` strictly optional at startup (`to_regclass` / `pg_extension` probe, falling back to lexical `tsvector + pg_trgm`) and verify prod Postgres major version + extensions *before* writing migrations.
  3. **v1 Vault AES-GCM `tag || ct` ordering & `ring` decryption:** v1 stores `nonce[12] || tag[16] || ciphertext`, whereas `ring::aead` expects `ciphertext || tag`. `migrate-v1` MUST reorder `tag || ct → ct || tag`, verify against the Node-generated test vector in [`memory-linear-migration.md:349-352`](/home/leo/zack-v2/docs/research/memory-linear-migration.md#L349-L352), and unseal every `key_version` row (testing both `ZACK_REQUEST_SECRET_KEY` and `ZACK_PREVIOUS_REQUEST_SECRET_KEY`) before cutover.
  4. **Issue prefix mismatch:** `API_CONTRACT.md:13` & `approved.html` use `Z-42`; `memory-linear-migration.md:191,226` uses `ZCK-42`. Standardize on `Z-<number>` and accept `ZCK-<number>` only as a read/migration alias.

---

### P1 — Architecture Gaps & 6-Hour-Build Pragmatism Traps (~5.5 h to 09:30 MEZ)

#### 5. [P1] Pragmatism Trap #1: Forced Postgres RLS + Composite Tenant FKs Across 40 Tables in a 5.5-Hour Sprint
- **Where:** [`ARCHITECTURE.md:20`](/home/leo/zack-v2/docs/ARCHITECTURE.md#L20).
- **Risk:** Writing and debugging Forced RLS policies + non-owner runtime DB roles + composite tenant FKs across 40 tables alongside migrations, sweep/outbox background workers, and `migrate-v1` is a notorious time sink (silent 0-row failures instead of errors).
- **Pragmatic path:** Keep `workspace_id` + composite indexes in the schema from minute 1, enforce principal scoping in one centralized `zack-core` transaction wrapper (`with_principal_tx`), and gate Forced RLS behind one clean migration + integration test *after* the 55-op vertical slice compiles and passes E2E — do not let RLS debugging stall the 09:30 live build.

#### 6. [P1] Pragmatism Trap #2: Full Offline-First SQLite Conflict-Rebasing Engine Simultaneously with 6 Rune Screens
- **Where:** [`ARCHITECTURE.md:85`](/home/leo/zack-v2/docs/ARCHITECTURE.md#L85) (4 local SQLite tables, optimistic overlays, crash rebuild, echo deduplication, overlay rebasing, dual-version conflict preservation).
- **Risk:** Building a full client-side CRDT/overlay-rebasing sync engine in parallel with 6 custom-styled Rune screens + 4 themes + `rune-mermaid` + virtualized lists in ~5.5 hours risks shipping a half-wired UI or corrupted local cache.
- **Pragmatic path:** Implement the normalized in-memory store + `GET /api/v1/sync` snapshot/delta hydration + durable SQLite cache + simple optimistic pending queue with server-wins `stale_revision` toast + Retry first. Defer multi-edit overlay rebasing to a follow-up pass once the core Inbox/Issues/Wiki/Vault flows work live end-to-end.

#### 7. [P1] Pragmatism Trap #3: Multi-OS Daemons, 5 Client Config Editors & Slack/GitHub Webhooks Before Core Vertical Slice
- **Where:** [`CONNECTOR_SPEC.md:38-55,95-106`](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md#L38-L55).
- **Risk:** Implementing Windows Task Scheduler, macOS launchd, OpenCode JSONC round-trip editing, Slack interactive OAuth, and optional Rune-WASM `/app/*` before the Linux core (`zack-server` + `zack-cli` + `zack-app` + `migrate-v1`) is green risks missing the 09:30 MEZ hard stop.
- **Pragmatic path:** Ship Linux first-class (`zack connect` + Claude Code/Codex/Antigravity MCP config merge + foreground/systemd `zack daemon` + `zack keys run` + GitHub HMAC webhook + `/approve/:id` HTML), and treat Windows Task Scheduler, Slack OAuth install, and `/app/*` WASM as phase-2 stretch targets.

#### 8. [P1] Phone Experience Gap: Where Does `mobile-inbox-390.png` Run if `/app/*` WASM is Optional?
- **Where:** [`CONNECTOR_SPEC.md:16,21,25`](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md#L16-L25) vs [`DESIGN_SYSTEM.md:162`](/home/leo/zack-v2/design/DESIGN_SYSTEM.md#L162).
- **Gap:** Rune desktop runs natively on macOS/Linux/Windows, while `/app/*` WASM is marked *optional*. That means on day 1, a user opening a decision link on their phone lands on server-rendered zero-JS HTML (`GET /approve/:id`, `<50 KB`), NOT Rune.
- **Fix:** Ensure `zack-server`'s `/approve/:id` and `/connect/:code` SSR templates faithfully mirror the `approved.html` mobile decision card (showing `Done/Next`, `STRIPE_RESTRICTED_KEY`, lease selector, and 1-tap `Release with key`) so the `<10 s` phone approval target holds on day 1 without needing WASM.

---

### P2 — Medium Discrepancies & Quality Risks

#### 9. [P2] Search & Memory Stemming/Ranking Divergence (`simple` Only vs German+English Team)
- **Where:** [`ARCHITECTURE.md:170-176`](/home/leo/zack-v2/docs/ARCHITECTURE.md#L170-L176) (`simple`-config `tsvector` + unweighted RRF) vs [`memory-linear-migration.md:57-61,150-192`](/home/leo/zack-v2/docs/research/memory-linear-migration.md#L57-L61) (`german` + `english` + `simple` `tsvector`, `pg_trgm.word_similarity_threshold = 0.45`, backlink boost).
- **Risk:** Using `simple` alone has zero German/English morphological stemming (`Rechnungen` will not match `Rechnung` in FTS).
- **Fix:** Keep `ARCHITECTURE.md`'s clean no-trigger fact model (explicit `supersedes`, no SQL trigger magic from research), but index `german` + `english` + `simple` `tsvector` (or set `pg_trgm.word_similarity_threshold = 0.45` in search transactions) so German queries find inflected words reliably.

#### 10. [P2] Cycles Model Friction (`project_id` Required vs Workspace-Wide `Cycle 27` UI) & `Sales/Product` Enum Naming
- **Where:** [`ARCHITECTURE.md:40`](/home/leo/zack-v2/docs/ARCHITECTURE.md#L40) & [`API_CONTRACT.md:33,98,101`](/home/leo/zack-v2/docs/API_CONTRACT.md#L33-L101) vs [`DESIGN_SYSTEM.md:280`](/home/leo/zack-v2/design/DESIGN_SYSTEM.md#L280) and `approved.html` (`Cycle 27` spanning 4 projects; `Sales | Product` toggle).
- **Impact:** Joining per-project cycles purely by matching `(start, end)` dates (`DESIGN_SYSTEM.md:280`) breaks if any project has a shifted date or omits a cycle, and `Side = sales | produkt` uses German `produkt` on the wire while `approved.html` displays English `Product`.
- **Fix:** Allow `project_id` to be nullable on `cycles` (workspace-wide default cycle, optional project override) and explicitly map `Side::Produkt ↔ "Product" / "Produkt"` in the UI layer so the client never sends `"product"` over the wire. Also remember `DESIGN_SYSTEM.md:230`'s note: dragging a card onto `Blocked` or `Needs you` in Rune must open a `blocks` relation picker or `request.ask` flow rather than calling `issue.transition`.

---

## Verification Checklist (Screenshots & Evidence)

All 9 cold-read PNGs were rendered from `/home/leo/zack-v2/design/approved.html` in headless Chromium (`1440×900` @2× and `390×844` @2×) with zero console or page errors:

- [`inbox-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-light-1440.png)
- [`inbox-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-dark-1440.png)
- [`inbox-glass-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/inbox-glass-1440.png)
- [`issues-list-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/issues-list-dark-1440.png)
- [`issues-board-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/issues-board-dark-1440.png)
- [`projects-roadmap-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/projects-roadmap-dark-1440.png)
- [`wiki-memory-light-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/wiki-memory-light-1440.png)
- [`agents-vault-dark-1440.png`](/home/leo/zack-v2/docs/qa/design-cold-read/agents-vault-dark-1440.png)
- [`mobile-inbox-390.png`](/home/leo/zack-v2/docs/qa/design-cold-read/mobile-inbox-390.png)
