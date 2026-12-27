# Zack v2 — Zero-Friction UX Audit Report

**Auditor:** Zero-Friction UX Auditor  
**Date:** 2026-12-27  
**Target:** Live `zack-server` (loopback `ZACK_DEV_MODE=1`, isolated workspace UUID on Postgres `127.0.0.1:54517/zack_v2`), `zack` CLI, Zero-JS HTML pages in headless Chromium (`159.0.8154.6` @2× DPR), and R3 Native Rune Desktop (`zack-app`, R3 median `9.35/10 PASS`).

---

## Executive Verdict

- **Overall Zero-Friction AirPods Score:** **8.8 / 10** (**PASS** on CLI Connect, Mobile 1-Tap Approval, Vault Execution, and Zero-JS HTML craft; **1 P0 + 3 P1** genuine friction cuts remain, led by Native Desktop cold-start auto-connect).
- **Zero-JS HTML Contract:** **100% PASS** — `0` `<script>` tags, `0` inline `on*` handlers, strict hash-locked `Content-Security-Policy` (`default-src 'none'`), `0 px` horizontal overflow on both `390×844` and `1440×900`, and **12.4–14.1 kB** uncompressed HTML (72%+ below the 50 kB cap).
- **Speed & Effort Targets:**
  - **Journey A (Cold `zack connect`):** **1.56 s** automated net wall-clock (~18–30 s realistic human cold start including email + OTP; **2.04 s** / 1 click on return visit) — **PASS** (`< 60 s` target).
  - **Journey B (Mobile 1-Tap `/approve/:id`):** **1 tap**, **61.6 ms** tap→confirm, **51.0 ms** sleeping-agent wake (~4–6 s human read + tap) — **PASS** (`< 10 s` target, with 1 P1 mobile fold fix recommended).
  - **Journey C (`prime --since last` & `keys run`):** **149–294 B** in **10.6–15.9 ms** (`prime`); **20.9–25.5 ms** (`keys run`) with verified `[REDACTED]` stdout scrubbing — **PASS**.
  - **Journey D (Native Rune Desktop Cold Start):** Inbox & Vault interactions are AirPods-grade (`1`/`Enter` decision flow, zero blank screens), **but** bare `zack-app` launch silently opens mock demo data instead of auto-loading `~/.zack` default profile (**P0**).

---

## 1. Live Zero-JS HTML Matrix (Headless Chromium @2× DPR)

All pages were fetched and rendered from a live `target/debug/zack-server` process (`origin=http://127.0.0.1:42199`, `ZACK_DEV_MODE=1`, isolated workspace `artesiana-zf-audit`).

| Route & Viewport | Status | Raw HTML Bytes | `<script>` / `on*` | Horizontal Overflow | Scroll Height vs Viewport | Primary CTA Rect (y) | Touch Targets | Screenshot |
| --- | --- | ---: | :---: | :---: | :---: | :---: | :---: | --- |
| `/connect/:code` (signed-out, `390×844`) | 200 | **12,945 B** | `0` / `0` | `0 px` | `844 / 844 px` | Above fold | `48 px` | *(exercised in Journey A)* |
| `/connect/:code` (signed-in, `390×844` @2×) | 200 | **13,145 B** | `0` / `0` | `0 px` | `844 / 844 px` | `524–572 px` (**above fold**) | `48 px` buttons | [connect-mobile-390.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/connect-mobile-390.png) |
| `/connect/:code` (signed-in, `1440×900` @2×) | 200 | **13,145 B** | `0` / `0` | `0 px` | `900 / 900 px` | `480–528 px` (**above fold**) | `48 px` buttons | [connect-desktop-1440.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/connect-desktop-1440.png) |
| `/approve/:id` (`390×844` @2×) | 200 | **14,092 B** | `0` / `0` | `0 px` | `1125 / 844 px` | `814–862 px` (**18 px past fold**) | `44 px` pills, `48 px` btns | [approve-mobile-390.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/approve-mobile-390.png) |
| `/approve/:id` (`1440×900` @2×) | 200 | **14,092 B** | `0` / `0` | `0 px` | `955 / 900 px` | `644–692 px` (**above fold**) | `44 px` pills, `48 px` btns | [approve-desktop-1440.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/approve-desktop-1440.png) |
| `/download` (`1440×900` @2×) | 200 | **12,408 B** | `0` / `0` | `0 px` | `900 / 900 px` | `N/A` (info card) | `N/A` | [download-desktop-1440.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/download-desktop-1440.png) |

**Companion endpoints measured:** `/setup.md` = **734 B** (`text/markdown`), `/install.sh` = **2,398 B** (`text/x-shellscript`).  
**Security headers verified on every HTML response:**
- `Content-Security-Policy: default-src 'none'; style-src 'sha256-hG2FLgFwuCsSbuKdKZYkv41i2bQ/2LWc9Py3J53OzXY='; form-action 'self'; frame-ancestors 'none'; base-uri 'none'`
- `Cache-Control: no-store`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`
- Canary secret (`sk_test_zf_audit_canary_99281`) confirmed **absent** from `/approve/:id` HTML (`canaryInHtml: false`).

---

## 2. Visual Inspection of All Captured PNGs

Every screenshot was visually inspected at high resolution:

1. **[connect-mobile-390.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/connect-mobile-390.png) & [connect-desktop-1440.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/connect-desktop-1440.png):**
   - Crisp hierarchy, zero clipping, generous touch targets (`316×48 px` on mobile). Everything—including `Approve connection`, `Deny`, and `Use another account`—sits cleanly inside `390×844` with zero scrolling.
   - Plain-English scopes (`Read issues, pages and requests`, `Create and change them`, `Ask for keys and use the ones you release`) avoid OAuth jargon. Private-record access defaults unchecked.
   - Minor polish: on `390 px`, wrapped lines inside `<dd>` under `May` share the same line-height as `<br>` gaps between the 3 permissions, visually blending them into one paragraph.
2. **[approve-mobile-390.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/approve-mobile-390.png) & [approve-desktop-1440.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/approve-desktop-1440.png):**
   - Clear sender/issue header (`claude-macbook hands over` + pill `Z-1 Stripe webhook signature verification`), clear route line, structured `<dl>` showing `STRIPE_RESTRICTED_KEY` (`payments, the value stays in the vault`), `Done`, `Next`, `Until`, segmented `15m 30m 1h 8h 24h` pills (`8h` pre-selected with Steel border + tint), and high-contrast `Release with key` CTA.
   - **Mobile fold issue (P1):** On `390×844`, the 3 context paragraphs (`need`, `reason`, `Finished when:`) plus a wrapped `on codex-hetzner` line push `Release with key` to `y = 814–862 px` (partially below `844 px`, and ~100 px below real iOS Safari viewport chrome). Also `claude-macbook to codex-hetzner on codex-hetzner` repeats the name when `device_label == agent`.
3. **[download-desktop-1440.png](file:///home/leo/zack-v2/docs/qa/zero-friction-snaps/download-desktop-1440.png):**
   - Clean, honest fallback card when `ZACK_RELEASE_BASE_URL` / `ZACK_RELEASE_PUBLIC_KEY` are unset (`cargo install --locked --path crates/zack-cli` + `zack connect --url <origin>`). Zero dead links, zero clutter.
4. **R3 Native Rune Desktop ([inbox-dark.png](file:///home/leo/zack-v2/docs/qa/rune-snaps/inbox-dark.png), [inbox-released.png](file:///home/leo/zack-v2/docs/qa/rune-snaps/inbox-released.png), [agents-connect.png](file:///home/leo/zack-v2/docs/qa/rune-snaps/agents-connect.png), [agents-connected.png](file:///home/leo/zack-v2/docs/qa/rune-snaps/agents-connected.png), [vault-dark.png](file:///home/leo/zack-v2/docs/qa/rune-snaps/vault-dark.png)):**
   - Exceptional visual restraint and information density: every Inbox card states who, what, key scope, Done/Next, default duration (`8 h`), and exact consequence of each numbered action (`1`/`2`/`3`/`Enter`), with an instant confirmation toast (`Z-42 · codex-hetzner started · key for 8 h | Open Vault`) advancing immediately to the next open item (`Z-38`).

---

## 3. Measured Live End-to-End Journeys

### Journey A — Cold `zack connect --url <origin>` (Target: `< 60 s`)

| Metric | Measured Value | Target / Note |
| --- | --- | --- |
| Commands run | **1** (`zack connect --url <origin> --label claude-macbook`) | Zero config edits |
| Typed fields (cold / return) | **2** (email + 6-digit OTP) / **0** (return visit) | Session cookie lasts 30 days |
| Clicks (cold / return) | **3** (`Send me a code` → `Sign in` → `Approve connection`) / **1** (return) | — |
| Context switches | **1** (terminal → browser; + mail for OTP on first login) | — |
| CLI start → device code printed | **27 ms** (`Code GZRF-5372`) | Instant |
| Approve click → profile + MCP + skills + first `prime` | **818 ms** (within 5 s RFC 8628 poll cadence) | Range: ~0.5–5.2 s |
| Total automated net wall-clock (cold) | **1.56 s** (`1,557 ms`) | Est. human cold: **18–30 s** (`< 60 s` **PASS**) |
| Total automated wall-clock (return visit, `codex-hetzner`) | **2.04 s** (`2,041 ms`) | Est. human return: **4–7 s** |
| Installed MCP clients | Claude Code (`.claude.json`) + Codex (`.codex/config.toml`) | Verified via live stdio handshake (`MCP server answers`) |
| Installed `SKILL.md` bytes | **847 B** (Claude Code) + **847 B** (Codex) | Exact frozen contract match (`847 B`) |
| Initial `prime` output | **153 B** (`through: "1"`) | Printed at end of `connect` |

### Journey B — Mobile 1-Tap `/approve/:id` Release (`390×844`, Target: `< 10 s`, 1 tap)

| Metric | Measured Value | Target / Note |
| --- | --- | --- |
| Pre-approval vault enforcement | **Blocked** (`exit != 0`, actionable `zack keys request` hint, 0 leak) | Verified before tap |
| Card evidence verified | `Done`, `Next`, `STRIPE_RESTRICTED_KEY`, `8h` (`480` min) pre-selected | `canaryInHtml: false` |
| Taps / typed fields / decisions | **1 tap** (`Release with key`) / **0** fields / **0** required changes | Default `8h` ready |
| Tap → 303 redirect → `"You released this work."` | **61.6 ms** (`0.062 s`) | Instant server-rendered form |
| Tap → sleeping `codex-hetzner` (`zack wait`) woken | **51.0 ms** (`0.051 s`, `332 B` signal payload) | Near-instant wake |
| Total human read + tap estimate | **~4–6 s** | **PASS** (`< 10 s` target) |

### Journey C — `zack prime --since last` & `zack keys run`

| Operation | Exact Output Bytes | Wall-Clock Latency | Verification |
| --- | ---: | ---: | --- |
| `zack prime --since last` (delta, `codex-hetzner`, run 1) | **294 B** | **15.9 ms** | `through: "8"`, 3 changes + 1 unread (< 1,500 B limit) |
| `zack prime --since last` (steady-state, run 2 / run 3) | **149 B** | **10.6 ms** / **27.3 ms** | Cursor advanced; `changes: []` |
| `zack prime` (full brief, `codex-hetzner`) | **149 B** | **10.9 ms** | Compact JSON |
| `zack prime --since last` (delta, `claude-macbook`) | **386 B** | **13.8 ms** | 5 changes + 1 unread |
| `zack keys run payments/STRIPE_RESTRICTED_KEY -- ...` (run 1) | `VERIFIED:[REDACTED]` | **25.5 ms** | Exact env match + **0 plaintext leak** |
| `zack keys run payments/STRIPE_RESTRICTED_KEY -- ...` (run 2) | `LEN:29` | **20.9 ms** | Repeatable < 30 ms vault redeem + exec |

### Journey D — Native Rune Desktop Cold Start (`zack-app`)

Reviewed R3 desktop captures (`inbox-dark.png`, `inbox-released.png`, `agents-connect.png`, `agents-connected.png`, `vault-dark.png`) alongside live cold-start wiring in [app.rs](file:///home/leo/zack-v2/crates/zack-app/src/app.rs), [state.rs](file:///home/leo/zack-v2/crates/zack-app/src/state.rs), [agents.rs](file:///home/leo/zack-v2/crates/zack-app/src/views/agents.rs), and [overlays.rs](file:///home/leo/zack-v2/crates/zack-app/src/views/overlays.rs):

- **Strengths:** Zero blank prompts on open (lands directly on top `Needs you` decision), keyboard-first (`1`/`2`/`3`/`Enter`/`R`/`H`/`E`/`Cmd+K`), explicit safety guard on `Revoke` (`Keep` replaces `Revoke`'s position so double-click never revokes), and instant post-decision progression with `Open Vault` toast.
- **Cold-start friction found:**
  1. `Args::login()` ([app.rs:47-70](file:///home/leo/zack-v2/crates/zack-app/src/app.rs#L47-L70)) never reads `~/.zack/default` (`ZACK_HOME`) and has no in-app Sign-In/Connect screen—launching `zack-app` directly always silently loads `State::mock()` with no demo banner.
  2. `connect_prompt()` ([state.rs:1174-1180](file:///home/leo/zack-v2/crates/zack-app/src/state.rs#L1174-L1180)) copies `zack connect --url <origin>` without mentioning `<origin>/install.sh` for fresh machines, while the UI note ([agents.rs:55](file:///home/leo/zack-v2/crates/zack-app/src/views/agents.rs#L55)) states `"The code works once, for 10 minutes"` before any code has been generated.
  3. `State::live()` ([state.rs:429](file:///home/leo/zack-v2/crates/zack-app/src/state.rs#L429)) hardcodes `s.bound = false`, forcing a terminal switch (`zack keys set`) whenever clicking `+ Add key` in live mode even when booted from a `--profile` that already holds an Ed25519 installation proof key.

---

## 4. Zero-Friction 10-Point AirPods Rubric

| # | Dimension | Score | Evidence |
| --- | --- | :---: | --- |
| 1 | **Cold Start (< 60 s to real value)** | **8.5 / 10** | CLI `zack connect` completes in 1.56 s net (~18–30 s human) and wires MCP + 847 B skills automatically; penalized because `zack-app` desktop cold launch silently falls into mock mode instead of auto-loading `~/.zack`. |
| 2 | **1-Tap Core Human Action (Mobile)** | **9.0 / 10** | `/approve/:id` releases work + 8 h key in 1 tap (61.6 ms confirm, 51 ms agent wake); docked 1.0 because `Release with key` sits at `y = 814–862 px` (below real iPhone Safari fold) on rich handoffs. |
| 3 | **Zero-JS & Speed Budget** | **10.0 / 10** | `0` `<script>`, `0` inline handlers, strict hash CSP, 12.4–14.1 kB raw HTML, `0 px` horizontal overflow across `390` & `1440`. |
| 4 | **Safe Defaults & Preview Before Commitment** | **9.5 / 10** | Consent card shows plain-English scopes + unchecked private opt-in; handoff card shows Done/Next/key/duration before release; `Revoke` swaps to `Keep` in place; vault key blocked before approval & scrubbed to `[REDACTED]`. |
| 5 | **No Blank Prompts / Highest-Value Next Job** | **9.5 / 10** | Desktop Inbox opens straight on top decision with pre-selected duration and numbered consequences; CLI errors include exact next runnable command. |
| 6 | **Return Visit Ergonomics** | **9.5 / 10** | Re-running `zack connect` repairs clients while keeping healthy sessions; 2nd agent connect takes 1 click / 2.04 s; `prime --since last` advances cursor (`149 B`, `10.6 ms`). |
| 7 | **Agent Token & Context Efficiency** | **9.5 / 10** | Frozen **847 B** `SKILL.md`, **149–386 B** `prime --since last` briefs, **10–27 ms** latency, and 2-tool Code Mode / 7-tool Grouped MCP parity. |
| 8 | **Copy Clarity & Restraint** | **8.5 / 10** | Calm, jargon-free copy everywhere; small mismatches in live desktop `Copy connect prompt` wording (`"The code works once..."` before a code exists) and repeated `on <agent>` label on `/approve/:id`. |
| 9 | **Mobile Ergonomics & Touch Targets** | **8.5 / 10** | `48 px` full-width buttons, `44 px` segmented lease pills, `16 px` inputs (no iOS zoom), `0 px` overflow; loses points only for vertical card height pushing CTA below fold and `<br>` permission wrapping on `/connect/:code`. |
| 10 | **Cross-Surface Continuity (CLI ↔ Phone ↔ Desktop)** | **6.0 / 10** | CLI ↔ Phone HTML handoff/wake is seamless (`51 ms`); Desktop `zack-app` is disconnected from `~/.zack` default profile and cannot store keys natively in live mode (`bound = false`). |
| | **Overall Weighted AirPods Score** | **8.8 / 10** | **Strong PASS on Server HTML + CLI + Vault; fix P0 Desktop auto-connect to clear 9.5+.** |

---

## 5. Genuine P0 / P1 Friction Cuts (Only High-Impact Remainers)

| Priority | Surface | Concrete Friction Cut | Before → After |
| :---: | --- | --- | --- |
| **P0** | Desktop (`zack-app`) | **Auto-discover `~/.zack/default` profile on launch + show Demo badge / Connect CTA when unconfigured** ([app.rs:47-70](file:///home/leo/zack-v2/crates/zack-app/src/app.rs#L47-L70)). | Double-clicking `zack-app` silently shows fake demo data with no connect UI → Automatically opens the live connected workspace (or shows an explicit `Connect workspace` prompt + `Demo` pill if `--mock` was requested). |
| **P1** | Mobile HTML (`/approve/:id`) | **Keep `Release with key` above the `390×844` iPhone fold** ([html.rs:1011-1102](file:///home/leo/zack-v2/crates/zack-server/src/html.rs#L1011-L1102), [style.css](file:///home/leo/zack-v2/crates/zack-server/src/style.css)): tighten mobile card vertical spacing, omit `on <machine>` when `machine == receiver`, and place secondary `reason` / `Finished when` concisely so `button.p` sits at `y ≤ 720 px`. | CTA at `y = 814–862 px` (requires scroll on iPhone Safari) → True 0-scroll, 1-tap release above the fold on `390×844`. |
| **P1** | Desktop (`zack-app`) | **Fix live `Copy connect prompt` + status copy** ([state.rs:1174-1180](file:///home/leo/zack-v2/crates/zack-app/src/state.rs#L1174-L1180), [agents.rs:55](file:///home/leo/zack-v2/crates/zack-app/src/views/agents.rs#L55)): include `<origin>/setup.md` fallback when `zack` isn't installed yet, and remove the misleading `"The code works once, for 10 minutes"` copy when no code has been minted yet. | Fresh agent without `zack` hits `command not found` + user expects an already-minted code → Single self-bootstrapping prompt that works on brand-new machines. |
| **P1** | Desktop (`zack-app`) | **Honor Ed25519 proof key from `--profile` in live mode** ([state.rs:429](file:///home/leo/zack-v2/crates/zack-app/src/state.rs#L429)) so `+ Add key` saves directly to the vault instead of forcing a terminal hop when the device is already cryptographically bound. | Live desktop `+ Add key` always says `"Device not verified"` and redirects to terminal → Native 1-dialog vault write on already-bound machines. |

*(Minor polish, non-blocking: render `/connect/:code` `May` permissions as a tight `<ul>` instead of `<br>`-separated lines so wrapped items stay visually distinct at `390 px`; consider defaulting `zack connect` URL or linking `/setup.md` from `/download`.)*

---

## 6. Teardown & Cleanliness Proof

- Live `target/debug/zack-server` stopped cleanly (`pgrep -af "/home/leo/zack-v2/target/debug/[z]ack-server"` → none running).
- Isolated Postgres workspace `artesiana-zf-audit` (`5c9d51f6-1c5f-45c7-b563-7ed5a7bb8e36`) and all dependent rows deleted (`SELECT count(*) FROM workspaces WHERE slug='artesiana-zf-audit'` → `0`).
- Temp homes and Chromium profile under `/tmp/zf-audit-*` removed.
- Strict file ownership respected: zero edits to Rust source files, migrations, or `Cargo.toml`/`Cargo.lock`.
