# Zack v2 — Final Release-Gate Review Round 2 Re-Check (Gemini 4 Neon High)

- **Reviewer:** Final Release-Gate Reviewer #2 — Round 2 Re-Check (Gemini 4 Neon High)
- **Target:** `/home/leo/zack-v2` at `HEAD` commit `869d238877d336f8ee74d81b327ea89bd2342148`
- **Date:** 2026-12-27
- **Prior Report:** `docs/qa/sol-loop-r1-neon.md` (at `9189dac`, 3 blocking doc sync items)
- **Scope:** Strictly read-only re-verification of all 3 Round 1 blocking items (`docs/DEPLOY.md`, `docs/ARCHITECTURE.md`, `docs/API_CONTRACT.md`), audit of updated `docs/qa/harness-deslop-and-lab.md`, and regression spot-check across commits `9189dac..869d238`.

---

## 1. Round 1 Blocking Items — ALL 3 RESOLVED

| # | R1 Blocker | Status at `869d238` | Verification Evidence |
|---|---|---|---|
| 1 | `docs/DEPLOY.md:201` stale `/download` warning claiming broken Windows CLI & Linux ARM64 links | **RESOLVED** | `docs/DEPLOY.md:216` now accurately states that Windows has no CLI yet, `/download` offers the exact 4 desktop targets and 3 Unix CLIs (`Linux x86-64` and both macOS targets) built by `desktop-release.yml`, there is no Linux ARM64 build, and a test compares the page with the workflow. Verified 1:1 against `crates/zack-server/src/html.rs:1460-1470` (`PLATFORMS`) and passing `html::tests::downloads_match_the_release_workflow`. Also verified the newly added B6 startup key check and `zack-server --rewrap-root` docs (`docs/DEPLOY.md:44-46, 63-77`) match `crates/zack-server/src/main.rs:25-30, 89-93, 167-200` and `crates/zack-server/src/vault.rs:1-165` accurately. |
| 2 | `docs/ARCHITECTURE.md:26` stating 40 application tables instead of 43 | **RESOLVED** | `docs/ARCHITECTURE.md:26` now states `**43 application tables** in Postgres: 40 core domain tables and 3 v1-compat tables (api_tokens, removed_logins, files)`, and rows 41–43 (`api_tokens`, `removed_logins`, `files`) are documented in the physical inventory table (`docs/ARCHITECTURE.md:69-71`). Confirmed via `grep -rn "CREATE TABLE" migrations/`: 40 tables in `0001_init.sql` + 3 tables in `0003_alignments.sql` = 43 persistent tables (`0008_sol_hardening.sql` adds only `audience_verified` columns and a transaction-local `TEMP TABLE ... ON COMMIT DROP`). Also confirmed `crates/zack-app/src/store.rs` still maintains exactly 4 local SQLite tables (`replica`, `pending`, `checkpoint`, `conflicts`). |
| 3 | `docs/API_CONTRACT.md:32-34, 92-94` missing optional `project.save`/`Project` fields and nullable `cycle.save`/`Cycle` `project?:Id` | **RESOLVED** | `docs/API_CONTRACT.md:29` (`project.save`) and `:100-101` (`Project`) now include `goal?:str,lead_id?:Id,start_date?:Date,target_date?:Date`. `docs/API_CONTRACT.md:31` (`cycle.save`) and `:103` (`Cycle`) now mark `project?:Id` optional. Verified field-for-field and optionality-for-optionality against `crates/zack-proto/src/dto.rs:327-376, 390-404, 2229-2278, 2298-2314`. |

---

## 2. `docs/qa/harness-deslop-and-lab.md` Audit — PASS (Accurate & Honest)

- **Live 3-tier blind dogfooding & A/B control (`docs/qa/harness-deslop-and-lab.md:155-169`):** Clearly records the 5 live blind runs (`Claude Opus 5.6` 63/63, `GPT-6.3 Astra` 63/63, `DeepSeek V4.1 Flash Fast` WITH skill 62/63 across 2 runs vs WITHOUT skill 61/63, 0 secret leaks across all 5 runs), honestly discloses the single remaining budget-tier miss (`T4` 5/6 using `form: "credential"` instead of `"text"`), and accurately bounds remaining gaps in `Still open` (`pass^3` without-skill trials across all 3 tiers, provider-reported cache-hit telemetry, and a held-out task suite).
- **Cited CLI ergonomics verified in code:** `zack ops --names` (`crates/zack-cli/src/lib.rs:40`, `commands.rs:124,210`), `skill.export --out <dir>` (`commands.rs:129,307`), and stdio MCP `SERVER_VERSION = "2.0.0"` (`crates/zack-cli/src/mcp_stdio.rs:29`).
- *Non-blocking editorial note:* The earlier `2efea02` top baseline sections of `docs/qa/harness-deslop-and-lab.md` still retain historical wording at line 15 (`"No language model took part"` for the initial scripted 3-run table) and `Findings for the product` items #2–#3 (`project.save` contract lag and stdio `0.1.0` version, both now fixed at `869d238`). Purely cosmetic; does not contradict the dated `2026-12-27` live dogfooding addendum. Also carry-over non-blocking note on `docs/ARCHITECTURE.md:26` still mentioning `vector 1.0.0`.

---

## 3. Regression & Hygiene Checks at `869d238` — PASS

- **Zero-slop diff check (`9189dac..869d238`):** `0` `.ts`/`.tsx`/`.js`/`.jsx`/`.mjs`/`.cjs`/`package.json` files added; `0` matches for `ideen`, `asse`, `clockify`, `openai`, `anthropic`, `sparkle`, or `chatbot` in `crates/` or `migrations/`.
- **Frozen MCP wire fixtures & base skill:** `scripts/verify-all.sh fixtures` passed byte-for-byte (`2,866 B` grouped, `830 B` Code Mode, `847 B` `SKILL.md`).
- **Live Rust unit & app tests at `869d238`:**
  - `cargo test --locked -p zack-proto --lib`: **2/2 passed**
  - `cargo test --locked -p zack-server --lib`: **20/20 passed** (including `downloads_match_the_release_workflow`)
  - `cargo test --locked -p zack-app --lib`: **30/30 passed** (including B11 identity-bound replica and B12 HTTPS-or-loopback origin guard tests)
  - `cargo test --locked -p zack-app --test app`: **20/20 passed**
  - `cargo test --locked -p zack-cli --lib`: **11/11 passed**

---

VERDICT: APPROVE
