# Zack v2 — Final Release-Gate Review (Gemini 4 Neon High)

- **Reviewer:** Final Release-Gate Cross-Family Product, Architecture & Zero-Friction Reviewer (Gemini 4 Neon High)
- **Target:** `/home/leo/zack-v2` at `HEAD` commit `9189dac8f5aa950555c50910e9d592856e3fde5f`
- **Date:** 2026-12-27
- **Scope:** Read-only code, architecture, Zero-Friction, docs/contract/cutover, brand, and launch-video release-gate audit.

---

## Executive Summary

All **product code, Rust/Rune purity, Zero-Friction fixes (`P3C-Fix-HTML` and `P3C-Fix-App`), frozen MCP wire contracts, Docker/CI workflows, and Launch Video factual claims PASS** release-gate verification.

However, the release gate stops on **3 concrete stale factual claims in core cutover/architecture/contract documentation** (`docs/DEPLOY.md`, `docs/ARCHITECTURE.md`, and `docs/API_CONTRACT.md`) that directly contradict the shipping code and migrations. All three are fast, zero-risk documentation syncs; once those 3 files match `9189dac`, Zack v2 is ready to replace `main` and deliver to Leo.

---

## 1. 100% Pure Rust & Rune / Zero Slop Verification — PASS

### Language, Runtime & Domain Hygiene
Scanned all files in `/home/leo/zack-v2` (excluding `.git/`, `target/`, `design/approved.html`, and `scripts/`):
- **0 TypeScript / JavaScript / Node / Bun artifacts:** `0` `.ts`, `.tsx`, `.js`, `.jsx`, `.mjs`, `.cjs`, `package.json`, `bun.lock*`, `tsconfig.json`.
- **Workspace composition:** `108` `.rs` files across 7 Cargo crates (`zack-proto`, `zack-memory`, `zack-vault`, `zack-core`, `zack-server`, `zack-cli`, `zack-app`), `7` SQL migrations (`0001`–`0007`), `1` static stylesheet (`crates/zack-server/src/style.css`, 59 lines), `1` POSIX shell installer (`crates/zack-server/src/install.sh`).
- **0 embedded LLM / AI chat / sparkles:** Grepping `crates/` for `openai|anthropic|gemini|sparkle|llm|chat_bot|chatbot|completions` returns only `.gemini/antigravity` local client-config paths in `crates/zack-cli/src/adapters.rs` and its tests. Zero model SDKs, zero inference calls, zero chat UI. Consistent with the `strace` proof in `docs/qa/harness-deslop-and-lab.md`.
- **0 Ideen / Asse / Clockify leaks:** Grepping `crates/` and `migrations/` for `ideen|asse\b|clockify` returns `0` matches.

### Brand Assets & Embedding
All three brand assets in `/home/leo/zack-v2/docs/brand/` are present, intact, and visually/structurally verified:
- `docs/brand/wordmark.svg` (`7,460 B`, SHA-256 `cce30b3e...`): Cleanly embedded via `include_str!` in both:
  - `crates/zack-app/src/views/mod.rs:18` (parsed into native Rune rounded-rect geometry for both the 16 px full wordmark and the collapsed 18×18 single-glyph `Z` lettermark).
  - `crates/zack-server/src/html.rs:39` (inlined in `<header>` on every HTML page with CSS theme-aware `#silver` stops, asserted by `crates/zack-server/tests/server_flows.rs:480`, included in Docker context via `.dockerignore` `!docs/brand`).
- `docs/brand/app-icon.svg` (`3,040 B`, SHA-256 `6f71e776...`) and `docs/brand/app-icon-1024.png` (`724,222 B`, SHA-256 `e82f2b73...`, crisp 1024×1024 raster verified visually): Preserved intact in `docs/brand/`.
  - *Non-blocking note:* Neither `app-icon.svg` nor `app-icon-1024.png` is currently wired into an HTML `<link rel="icon">` route (consistent with `zack-server`'s strict `CSP: default-src 'none'`) or OS `.app`/`.msi` bundle metadata (`desktop-release.yml` ships bare archives today). Keep intact for signed OS packaging and optional `/favicon.svg` follow-up.

---

## 2. Zero-Friction Re-Verify (`P3C-Fix-HTML` & `P3C-Fix-App`) — PASS

### `P3C-Fix-HTML` (commit `6e45b65`)
- **Verified in source:** `crates/zack-server/src/style.css:48-59` (`@media(max-width:520px)` tightens vertical margins/padding/line-height and sets `dl` to `64px 1fr` while keeping 48 px buttons, 44 px lease pills, and 16 px inputs) and `crates/zack-server/src/html.rs:1093` (suppresses redundant `on <machine>` when `machine == receiver`, asserted in `server_flows.rs:2193`).
- **CSP & Zero-JS:** `POLICY` (`crates/zack-server/src/html.rs:42-47`) hashes `include_str!("style.css")` dynamically at startup, so the CSS update remains strictly hash-locked. Zero `<script>` tags and zero inline `on*` handlers anywhere in `html.rs`.
- **Independent headless Chromium 1243 verification** (exact `style.css` + `wordmark.svg` + `/approve/:id` Journey B handoff HTML, `14,303 B` raw):
  - **`390×844` (iPhone):** Primary CTA `Release with key` lands at `y = 597–645 px` (well above the `844 px` fold and iOS Safari ~720 px chrome fold; reaches `637–685 px` with a 3rd context paragraph), `overflowX = 0 px`, `scrollHeight = 844 px`, `ctaHeight = 48 px`, `scripts = 0`.
  - **`320×568` (narrow mobile):** `overflowX = 0 px`, `scrollWidth = 320 px`, `ctaHeight = 48 px`, `scripts = 0`.

### `P3C-Fix-App` (commits `b7c86b0` + `9189dac`)
- **Auto-discover saved profiles on bare launch:** `crates/zack-app/src/app.rs:62-159` (`Args::start`, `discover`, `saved`) resolves `ZACK_HOME`, `XDG_CONFIG_HOME/zack`, `$HOME/.config/zack`, and `$HOME/.zack`, reads `default-profile` / `default` or auto-selects a single saved profile across both nested `profiles/<id>/profile.json` and flat `profiles/<id>.json`. Flags (`--mock`, `--profile`, `--url`) and deterministic snapshot modes (`--snap`/`--tree`/`--scene`/`--script`) cleanly bypass device discovery.
- **Explicit Demo / Connect pill when empty:** `State::demo` (`crates/zack-app/src/state.rs:422-430`) sets `s.demo = true`, rendering the `"Demo data · Connect"` dock pill (`views/mod.rs:317-340`) and opening `Overlay::Connect` (`views/overlays.rs:685-723`) with editable server URL and copyable `zack connect --url ...`, while `--mock` keeps `s.demo = false` so visual snapshots stay deterministic.
- **Self-bootstrapping connect prompt:** `State::connect_prompt()` (`crates/zack-app/src/state.rs:1203-1213`) produces `Read <origin>/setup.md and run zack connect --url <origin> to connect yourself to this workspace.`, and `views/agents.rs:53-57` replaces the stale `"The code works once, for 10 minutes"` copy in live mode.
- **Bound Ed25519 `+ Add key` without SQLite secret writes:** `State::live` sets `s.bound = handle.bound` (`state.rs:435`). `Act::SaveKey` (`state.rs:1850-1890`) refuses offline, clears `SecretInput` immediately, and dispatches `Cmd::Key` (`sync.rs:25-26, 355-360, 429-460`) straight to `POST /api/v1/op/key.set` (`expected: "0"`) with reloaded bearer token and frozen Ed25519 proof headers (`X-Zack-Timestamp`, `X-Zack-Nonce`, `X-Zack-Proof`), completely bypassing `Store::push`/`pending`/`conflicts` (`store.rs` holds only `replica`, `pending`, `checkpoint`, `conflicts`).
- **Live test verification run during this review:**
  - `cargo test --locked -p zack-app --lib`: **22/22 passed** (including `a_bare_launch_opens_the_saved_workspace`, `flat_profiles_work_and_no_installation_key_means_unbound`, `without_a_profile_the_demo_says_so`, `mock_and_scenes_never_look_at_this_device`, `a_bound_window_saves_a_key_signed_and_never_on_disk` with SQLite + WAL canary scan, and `the_live_connect_prompt_works_on_a_fresh_machine`).
  - `cargo test --locked -p zack-app --test app`: **20/20 passed** (including `sample_data_says_so_and_leads_to_a_real_workspace`).
  - `cargo test --locked -p zack-proto --lib`: **2/2 passed**; `cargo test --locked -p zack-server --lib`: **20/20 passed** (including `downloads_match_the_release_workflow`).
  - `scripts/verify-all.sh fixtures`: **PASS** (`2866` / `830` / `847` bytes exact match with `docs/API_CONTRACT.md`).

---

## 3. Contract, Docs, CI/Docker & Cutover Readiness Check — REQUEST_CHANGES (3 Concrete Stale Doc Claims)

| File | Status | Findings |
|---|---|---|
| `README.md` | **PASS** | Accurate across all claims: Rust `1.100.1`, 55 ops, `2,866 B` / `830 B` MCP catalogs, `8,000 B` offload, 7 crates, Docker quickstart, `scripts/verify-all.sh`, `full_stack_e2e.rs`. |
| `Dockerfile` & `.dockerignore` | **PASS** | `rust:1.100.1-slim-trixie`, builds `zack-server` + `zack-cli --features zack-cli/migration`, non-root `USER 65532:65532`, `MIGRATIONS_DIR=/app/migrations`, `ZACK_COMMIT` from `ZACK_GIT_SHA`/`RAILWAY_GIT_COMMIT_SHA`, `HEALTHCHECK /api/health`, allowlist `.dockerignore` includes `!docs/brand`. Matches `crates/zack-server/src/main.rs` and `health.rs`. |
| `.github/workflows/ci.yml` | **PASS** | Runs frozen MCP bytes, `fmt`, `clippy -D warnings`, full `cargo test` against `pgvector/pgvector:pg17` (Postgres 18 delta honestly flagged as pre-cutover Blocker #2 in `DEPLOY.md`), `zack-app --mock --snap` pixel check, and Docker image + non-root UID 65532 + commit health probe. |
| `.github/workflows/desktop-release.yml` | **PASS** | Builds 4 desktop targets + 3 Unix CLIs (7 files + `SHA256SUMS` + optional Ed25519 `SHA256SUMS.sig`), opens draft prerelease only, never touches v1 R2 bucket or `latest.json`, verified 1:1 against `crates/zack-server/src/html.rs` `PLATFORMS`. |
| `docs/crutch-register.md` | **PASS** | Honest `0 crutches` baseline; accurately states no claim is made about live LLM performance/behavior until multi-tier LLM runs complete. *(Non-blocking suggestion: add a one-line link to `docs/qa/harness-deslop-and-lab.md` for the completed wire-capture + 9/9 scripted lab bench.)* |
| **`docs/DEPLOY.md`** | **STALE CLAIM (Blocking #1)** | Line 201 states: *"although `/download` links a Windows and a Linux ARM64 build. Those two links lead nowhere."* This is **false/stale**: `crates/zack-server/src/html.rs:1421-1458` (`PLATFORMS`) already fixed `/download` to emit `command = false` for Windows and omit Linux ARM64 completely, offering only the 3 Unix CLIs + 4 desktop archives (`downloads_match_the_release_workflow` asserts exact 1:1 parity with `desktop-release.yml`). All other `DEPLOY.md` sections (blockers 1–3, Railway probe, env vars, vault rotation, cutover & rollback) are accurate and honest. |
| **`docs/ARCHITECTURE.md`** | **STALE CLAIM (Blocking #2)** | Line 26 asserts: *"Exactly **40 application tables** in Postgres."* (and lists 40 rows). In reality, `migrations/` creates **43 application tables**: `0001_init.sql` (40 tables) + `0003_alignments.sql` (`api_tokens`, `removed_logins`, `files` — all forced-RLS tenant tables, two of which are checked by `health.rs` and `DEPLOY.md` step 8). *(Also soften line 26's `extension vector 1.0.0` note since `pgvector:pg17` ships `0.8.x` and `check_extensions` treats `vector` as optional.)* |
| **`docs/API_CONTRACT.md`** | **STALE CLAIM (Blocking #3)** | Two wire schema drifts against `crates/zack-proto/src/dto.rs` (also partially noted in `docs/qa/harness-deslop-and-lab.md` Finding #2):<br>1. Row 10 `project.save` (line 32) and `Project` (line 92) omit 4 live optional fields present in `dto.rs:327-370, 2229-2270`: `goal?:str, lead_id?:Id, start_date?:Date, target_date?:Date`.<br>2. Row 12 `cycle.save` (line 34) and `Cycle` (line 94) list `project:Id` as required, whereas `dto.rs:399, 2307` and `0003_alignments.sql:18` make `project?:Id` optional for workspace cycles.<br>*(All 55 operations — 20 reads, 31 writes, 4 destructive — and frozen 2,866 B / 830 B / 847 B fixtures match code byte-for-byte.)* |

---

## 4. Launch Video Fact-Check (`zack-launch.mp4` + `FILM_QA.md`) — PASS

Directly inspected `/home/leo/zack-v2-film/assets/out/zack-launch.mp4` (frames + transcript), `/home/leo/zack-v2-film/bloodshot/src/examples/flagship/zacklaunch.blood`, `/home/leo/zack-v2-film/generate_vo.py`, and `/home/leo/zack-v2-film/FILM_QA.md`:

- **Zero factual contradictions with what Zack v2 ships today:**
  - Inbox `Enter` key releasing `Z-42` with `STRIPE_RESTRICTED_KEY` for `8 h` (`Z-42 · codex-hetzner started · key for 8 h | Open Vault`): verified in `crates/zack-app/src/keys.rs:277` and passing test `enter_releases_z42_in_the_next_frame`.
  - Shortcuts shown (`J`/`X`, `V` board, `⌘ K` palette, `Space` peek, `⇧ V` themes): all verified in `crates/zack-app/src/keys.rs` (`FILM_QA.md` transparently notes `⌘K` vs Linux capture `Ctrl K`).
  - Four themes (`Pure Light`, `Obsidian Dark`, `True Black`, `Subtle Glass`) and five accents (`Steel`, `Ember`, `Cobalt`, `Emerald`, `Indigo`): verified in `crates/zack-app/src/theme.rs:14-60`.
  - Wiki links, temporal facts struck through when superseded, hybrid search: verified in `zack-memory`, `zack-app/src/views/wiki.rs`, and `the_facts_scene_shows_superseded_facts`.
  - One-command connect (`zack connect --url https://zack.artesiana.de`): exact CLI command syntax.
  - Code Mode MCP (`2 tools · 830 bytes`): exact match to `MCP_CODE_TOOLS_LIST_JSON` (`830 B`, `execute` + `apply`).
  - `100% Rust. Native Rune. Zero AI bloat.`: verified (`FILM_QA.md` honestly notes the 1 CSS file + SQL migrations).
- **Pre-publish external dependencies are honestly disclosed in `FILM_QA.md` ("Open before publishing"):**
  1. `zack.artesiana.de` still serves v0.12.0 — deploy v2 before publishing the film publicly.
  2. `github.com/duozokker/zack` must receive the v2 push before publishing the film publicly.

---

## Blocking Items Required Before Replacing `main`

1. **`docs/DEPLOY.md` (line 201):** Remove the stale statement claiming `/download` links broken Windows CLI and Linux ARM64 builds; state accurately that `/download` matches `desktop-release.yml` (3 Unix CLI binaries + 4 desktop app archives, Windows CLI not built yet).
2. **`docs/ARCHITECTURE.md` (line 26 & physical inventory table):** Update `"Exactly **40 application tables** in Postgres"` to **43 application tables**, adding rows 41–43 for `api_tokens`, `removed_logins`, and `files` from `migrations/0003_alignments.sql` (and optionally replace `vector 1.0.0` with `vector` / `pgvector` optional extension wording).
3. **`docs/API_CONTRACT.md` (lines 32, 34, 92, 94):** Sync `project.save` / `Project` to include `goal?:str,lead_id?:Id,start_date?:Date,target_date?:Date` and sync `cycle.save` / `Cycle` to mark `project?:Id` optional, matching `crates/zack-proto/src/dto.rs`.

VERDICT: REQUEST_CHANGES
