# Zack v2 Final Release Gate

Reviewed commit `9189dac8f5aa950555c50910e9d592856e3fde5f` on 2026-12-27. Scope includes every P1 in the five prior crate audits, migrations `0001` through `0007`, and the six requested integration commits. The gate found **0 P0 and 12 blocking P1**. Findings below come from tracing the code and contract. The automated checks and their scope are recorded at the end.

## Blocking release findings

### B1 [P1] Migration 0006 promotes previously private history

`migrations/0006_memory_hardening.sql:41` and `:46–51` take every legacy version, fact and alias's audience from the current page. `:56–76` reconstructs edge audiences from current source and endpoint state. A page sanitized and published before this migration can therefore have its earlier private versions, old slugs and derivatives backfilled as workspace-visible. The old schema held no per-version scope (`migrations/0001_init.sql:429`), and the post-migration history filter trusts the backfill (`crates/zack-memory/src/pages.rs:365`). The current write path preserves audience, but the original P1 still applies to upgraded data. **Minimal fix.** Preserve proven historical audiences and quarantine ambiguous legacy dependencies and revisions as owner-only. Keep the current published version and its current slug visible.

### B2 [P1] Fact creates still reveal whether a private ID is reserved

`crates/zack-memory/src/facts.rs:133–167` returns `NotFound` for an existing hidden ID and inserts successfully for an unused client-supplied ID. The original issue was the distinguishable create result. The revised error code preserves that distinction. **Minimal fix.** Allocate fact IDs on the server, or use workspace-and-creator-scoped create identifiers so another member's reservation cannot affect creation.

### B3 [P1] Portable export still includes unreviewed shared text

`crates/zack-memory/src/export.rs:52–87`, `:90–175`, `:273` and `:414` restrict typed provenance and mask selected credential prefixes. The renderer still exports arbitrary shared page Markdown, including incident details and credential formats outside the prefix rules. A shared scope and procedure label do not record approval for a portable artifact. This leaves the original export P1 open against `docs/ARCHITECTURE.md:191`. **Minimal fix.** Require a reviewed, revision-bound selection of portable pages and fact fields, default to omission without that approval, and include eligible evidence fields in the same review.

### B4 [P1] The browser decision card bypasses linked-issue authorization

`crates/zack-server/src/html.rs:730–758` selects the raw request body based on recipient identity. `:837–889` renders question, reason, fallback and handoff fields even when the linked issue fails `visible_issue`. An ask recipient can reopen the same approval URL after the issue is made private and still see the text that Core restricts in `crates/zack-core/src/requests.rs:140–149` and `:635–667`. **Minimal fix.** Load the card through the Core request projection or use the same linked-issue predicate before reading its fields. Apply it on form rendering and submission, with only the restricted invitation visible when that is all the recipient may see.

### B5 [P1] Delta pages separate the effects of one atomic commit

`crates/zack-core/src/sync.rs:1277–1308`, `:1332–1355` and `:1555–1575` project current rows and omit an earlier upsert if a later commit wrote that object. If one batch writes two rows and a subsequent transaction edits just one, the frame for the batch can contain only the other row. This also happens when the later edit lands between requests for a listing whose `high_water` was already pinned. The snapshot fix and convergence tests do not establish the per-frame guarantee in `docs/ARCHITECTURE.md:73` and `docs/CONNECTOR_SPEC.md:63`. **Minimal fix.** Persist versioned upsert projections or equivalent revision references for each commit. Return those revisions after current authorization checks.

### B6 [P1] Operational vault rotation cannot retire the old root

`crates/zack-server/src/main.rs:11–21` loads the previous root, and `crates/zack-vault/src/store.rs:422` can rewrap both envelope tables transactionally. The executable never checks stored envelopes at startup or invokes rewrap. `docs/DEPLOY.md:60–64` explicitly requires the old root to remain configured and permits only one operational rotation. An operator cannot safely retire a compromised root while retaining access to its stored values. **Minimal fix.** Expose a verified maintenance path for tenant-scoped rewrap and reject startup or key retirement when live envelopes still require a missing or unusable root. Verify both envelope tables and leave short-lived transport-key rollover semantics intact.

### B7 [P1] Legacy Code Mode reservations stop binding the original payload

`crates/zack-core/src/auth.rs:404–423` accepts a legacy `op='apply'` row with an empty result even after the incoming digest fails comparison. The old server wrote precisely that row before dispatching individual items. If it committed a prefix and stopped, the current server can replay the old prefix and commit a changed suffix under the same outer idempotency key. A reservation for a call that committed no members also accepts a changed payload. **Minimal fix.** Refuse mismatched legacy reservations. If retaining retries for upgraded installations, validate each reservation under its original encoding before resuming the exact payload and replacing the receipt with the current format.

### B8 [P1] GitHub transition authority outlives the source installation

`crates/zack-server/src/webhooks.rs:347–394` builds a synthetic connection from the audit binding without checking the source connection's revocation, archiving or live write permission. `:427–451` reads PR state in a separate transaction and `:477–495` dispatches using the synthetic identity. Core checks that identity, so revoking the original installation leaves its automation active. A postponed step can also run after the connector or binding changes between the read and dispatch. **Minimal fix.** Record the source binding connection with the step and revalidate the live installation, connector configuration and link state within the same workspace-locked transaction as the reducer. Treat an invalidated step as skipped and keep the delivery idempotent.

### B9 [P1] CLI export path checks do not constrain the write itself

`crates/zack-cli/src/export.rs:23–38` and `:77–98` check paths and then re-resolve them for creation and replacement. `crates/zack-cli/src/profile.rs:480–500` opens a parent handle for sync, but creates the temporary file and renames by absolute path. A path component changing concurrently under an ordinary shared output checkout can move the write or overwrite outside the selected root. Static symlink tests cover links already present at inspection time. **Minimal fix.** Anchor mkdir, create, rename, cleanup and sync to verified directory descriptors, with no-follow resolution for each component. [Linux path-resolution primitives](https://man7.org/linux/man-pages/man2/openat2.2.html)

### B10 [P1] CLI profile locks still rely on a replaceable ancestor in shared Unix configurations

`crates/zack-cli/src/profile.rs:236–269` and `:338–374` correctly check leaf handles using `O_NOFOLLOW`, ownership and inode identity. `:412–435` treats a writable directory whose GID equals the effective UID as trusted, without establishing that its group has only one member. This can admit a replaceable ancestor. `lock`, `load` and `save` then resolve paths separately (`:153–187`), so the verified lock inode does not pin subsequent profile I/O to its directory. **Minimal fix.** Use verified directory handles throughout profile locking and persistence. As a smaller supported-path restriction, reject non-sticky group-writable ancestors and validate ancestry before creating or repairing the store.

### B11 [P1] Desktop replica identity can collide across profiles

`crates/zack-app/src/app.rs:130–146` accepts flat profiles and `:180–194` keys SQLite by a lossy normalized origin and profile basename. Two supported profiles from different homes with the same basename and server share a replica even when they represent different workspaces or actors. `crates/zack-app/src/sync.rs:113–117` also accepts changed credentials from that file without checking identity. The worker publishes cached workspace data before network validation and flushes pending writes before pull (`:253–283`, `:369–381`). That can display another workspace's cached data and submit its pending writes under the new login. **Minimal fix.** Bind the replica, pending queue and credential reload to canonical origin and verified workspace, actor and installation IDs. Verify the store binding before publishing or draining it. Treat an identity change as a switch to a separate store.

### B12 [P1] Desktop Add key accepts a cleartext remote destination

`crates/zack-app/src/app.rs:70–75` allows `--url` to replace a bound profile's origin. `crates/zack-app/src/sync.rs:106–110` and `:156–181` accept the resulting origin without the CLI's validated origin policy (`crates/zack-cli/src/client.rs:39–76`). The new Add key flow serializes the plaintext value and includes it in a POST at `crates/zack-app/src/sync.rs:422–458`. A cleartext remote configuration sends the value before the server can refuse the request. **Minimal fix.** Apply the shared HTTPS-or-loopback origin validation before any profile-backed request. Bind private writes to the validated profile origin and keep redirects disabled.

## Prior P1 verification matrix

All row labels identify the corresponding finding in [memory](review-memory.md), [CLI](review-cli.md), [server](review-server.md), [Core](review-core.md), or [vault and migrations](review-vault-migrations.md).

| Area | Prior P1 | Disposition at `9189dac` and evidence |
|---|---|---|
| Memory | Private revisions and aliases published with the page | Closed for current writes by stored audiences and scope checks in `pages.rs:50` and `:365`, and private alias lookup in `scope.rs:121`. Legacy backfill remains open in B1. |
| Memory | Previously private facts and user edges published with the page | Closed for current writes by the insert-time audience and read predicates in `facts.rs:124–167`, `graph.rs:18` and `:110–186`. B1 covers legacy rows. |
| Memory | Concurrent scope change leaks a newly private revision | Closed on dispatcher reads. `zack-core/src/lib.rs:264–272` sets `REPEATABLE READ, READ ONLY` before workspace scoping, viewer load and page retrieval. |
| Memory | UUID-form wiki provenance bypasses filtering | Closed for newly written facts and proofs by canonical refs in `facts.rs:164` and `pages.rs:277–299`. Migration 0006 resolves old wiki references alias-first and then by UUID. B1 covers unknown historical audiences. |
| Memory | Private access ignores the live connection grant | Closed. `scope.rs:23–45` resolves the accountable human and connection scope, exercised by `memory_flows.rs:1898` and Core's connection-specific witness. |
| Memory | Creates confirm private slugs and fact IDs | Private slug namespaces are scoped by owner, with a separate shared reservation (`0006:107–115`, `pages.rs:181–204`). Fact IDs remain open in B2. |
| Memory | Dispatcher skips memory sync and authorization hooks | Closed. `zack-core/src/lib.rs:228–255` calls `sync::before/after` and records receipt context. `sync.rs:499–516` bumps the epoch on narrowing and records the page event. `auth.rs:490–505` reprojects cached page results. |
| Memory | Replica exposes facts with private sources | Closed for current canonical facts. `zack-core/src/access.rs:398–433` recursively checks the fact chain and `sync.rs:1019–1045` uses that visibility. Covered by the revocation and canary suite. |
| Memory | Predecessor reveals hidden successor | Closed. `facts.rs:26` and `sync.rs:1019–1045` check successor visibility before projecting its ID. |
| Memory | Credentials and case-specific material in portable export | Open in B3. Provenance filtering and redaction now cover known cases. |
| CLI | Profile lock and directory identity | Partial. Leaf and ownership checks work and `cli_flows.rs:332` covers static symlinks. B10 covers shared writable ancestry. |
| CLI | Lost refresh response turns into self-revocation | Closed. `client.rs:23–24` and `:418–475` enforce and persist a 24-second deadline inside the server grace. The lost-response and restart tests cover it. |
| CLI | Reconnect reuses an installation's delivery state | Closed for CLI delivery. `connect.rs:224–252` resets the connection cursor and `daemon.rs:177–228` isolates the journal by connection. `client.rs:541–550` pins open clients. Desktop is covered by B11. |
| CLI | Vault environment variables redirect child configuration | Closed. The shared `keys.rs:83–85` policy rejects the `GIT_CONFIG` family alongside the other reserved prefixes. |
| CLI | Closed hook stdin can still acknowledge a delivery | Closed. `daemon.rs:623–654` checks and propagates the stdin write under the hook deadline. `cli_flows.rs:2819` covers the failed write. |
| CLI | Offload cleanup traverses an outside directory | Closed for validated profile roots. `mcp_stdio.rs:520–540` refuses symlink directories and restricts cleanup to generated owner-owned files. `cli_flows.rs:1560` covers the original case. See B10 for the remaining ancestor trust issue. |
| CLI | Stdio batch commits a prefix on error | Closed for current reservations. Stdio uses HTTP `apply` and the real full-stack failure witness at `full_stack_e2e.rs:635` showed rollback. B7 covers legacy reservations. |
| CLI | Large apply result URI already expired on return | Closed. `client.rs:809–889` retrieves chunks under the original HTTP session and the stdio bridge offloads locally. `cli_flows.rs:1804` covers ordering. |
| Server | Legacy bearer can approve its own key request | Closed. `auth.rs:67–78`, `:103–121`, `api.rs:142`, and `mcp.rs:1036` enforce human assurance on the relevant dispatch surfaces. |
| Server | HTTP listener accepts credentials without the configured HTTPS boundary | Closed for default loopback mode and conditional on documented trusted ingress in production. `main.rs:64–74` and `lib.rs:183–215` enforce the guard before reading credentials or bodies. External proxy mode requires a listener reachable only through the trusted ingress, as documented at `docs/DEPLOY.md:47`. This review did not validate the actual Railway perimeter. |
| Server | Code Mode apply commits a prefix | Closed for new batches. `mcp.rs:1008–1081` invokes `dispatch_batch`, and `zack-core/src/lib.rs:169–198` places reservation, writes and receipts under one commit and publishes afterward. Runtime review outcomes abort a fresh multi-item batch. B7 covers older reservations. |
| Server | Offloaded withdrawn page remains readable | Original direct-page case closed. `mcp.rs:503–646` records page dependencies and `:790–808` checks current visibility before serving a chunk. `access.rs:327–330` excludes archived pages. |
| Server | Startup ignores previous deployment key | Closed as a compatibility setting. `main.rs:11–21` and `keys.rs:16–42` validate and load the configured current and prior epochs. `server_flows.rs:652` exercises rollover of live auth. B6 covers retirement. |
| Server | OAuth reconnect and revocation lock in opposite order | Closed. OAuth issuance/revocation serialize on workspace before the token family; `oauth.rs:587–615` shows the lock order and subsequent fresh check. |
| Server | HTML can approve a truncated proposal | Original truncation case closed. `html.rs:637–666` detects incomplete display, `:925–964` loads before values and `:1359–1360` applies the gate to POST as well. `server_flows.rs:2361` covers large proposals. B4 is the separate request ACL defect. |
| Core | Standalone key decision bypasses linked handoff | Closed. `lib.rs:409–412` checks the linked handoff before standalone grant. `core_flows.rs:2072` covers the joint decision. |
| Core | Presence reveals private issue IDs | Closed. The session projection uses current viewer visibility across directory, sync and replay. `core_flows.rs:2126` covers reader-specific results. |
| Core | Audit retains private view/issue/evidence data | Closed for the reported shapes. `audit.rs:33–81` intersects stored audience and live scope and redacts evidence; `sync.rs:1320–1329` filters event IDs using that same authorized event set. |
| Core | Publishing reveals prior private title or slug in audit | Closed for current writes. `sync.rs:499–516` restricts the diff when either side is private and projects the published record independently. |
| Core | Request detail outlives linked issue ACL | Closed through the Core request/list/wait projection and replay (`requests.rs:140–149`, `:538–616`, `:635–667`). The HTML companion remains open in B4. |
| Core | Idempotency receipts authorize only one event and return saved data | Closed for the original request/key cases. `auth.rs:442–545` reprojects saved data and request/key projections recheck scope, including the linked issue. |
| Core | Graph sync leaks relation and tombstone | Closed for current writes. `sync.rs:562–569` derives the deletion audience and `:1057–1090` checks edge scope, endpoints and source. `core_flows.rs:2837` covers removal. |
| Core | Agent completion lacks explicit grant | Closed. `issues.rs:85` checks `commit` or `complete` for authorized work, and `:1128–1180` passes completion authority to the reducer. |
| Core | Pinned snapshot/delta can read beyond its commit | Snapshot object data is now frozen, with viewer and epoch checks (`sync.rs:1370–1405`, `:1483–1541`). The delta/whole-commit portion remains open in B5. |
| Core | Addressed delivery cannot recover from retention gap | Closed. `requests.rs:2088–2216` rebuilds and orders addressed work and outcomes from durable records. `core_flows.rs:2370` exercised recovery and acknowledgement. |
| Core | Supported server path never sweeps | Closed for the documented single runtime workspace. `main.rs:122–138` starts the worker; `sweep.rs:19–30`, `:44–62` schedules and scopes it. `full_stack_e2e.rs:887` uses the ordinary role and a real startup/SIGTERM. |
| Core | Incremental v1 import leaves rotated credential on the old version | Closed on the supported import. `migrate_v1.rs:1166–1178` fingerprints the head and `:1448–1495` advances it only when the target still matches the previously imported head. The migration test covers rotation and divergent writes. |
| Vault | Reject fails after key rotation or recipient disconnect | Closed. `leases.rs:476–538` applies live key/connection checks to approval and permits rejection of the bound pending card. `vault_flows.rs:1064` covers both cases. |
| Vault | Unread one-use ciphertext survives expiry | Closed on the supported server path. `one_use.rs:113–141` erases the wrapped DEK and ciphertext in a scoped transaction. `zack-core/src/sweep.rs:77–85` also attempts the purge when the rest of the sweep fails. The restricted-role test and startup witness passed. |
| Vault | Root cannot be rotated and retired | Partial and blocking in B6. Rewrap and rollback tests pass, but there is no production entry point. |

PostgreSQL documents the transaction-wide snapshot used by the dispatcher. [PostgreSQL 18 transaction isolation](https://www.postgresql.org/docs/18/transaction-iso.html#XACT-REPEATABLE-READ)

## Migration and integration verification

| Scope | Evidence and result |
|---|---|
| `0001_init.sql` | Live PostgreSQL created the baseline schema with the required crypto and text-search extensions plus pgvector. Vault and tenant fixture tests exercised the foreign keys, lease and one-use lifecycle. |
| `0002_rls.sql` | Live migration inventory asserted 43 application tables under forced RLS after all migrations and workspace isolation under `zack_runtime`. The separate race fixture exercised canary checks across 25 tables. |
| `0003_alignments.sql` | The typed flows passed for handoff-bound keys, token and removed-login handling, and workspace versus project cycles. The migration inventory included RLS for the added tables. |
| `0004_project_side.sql` | Project flow covers optional sides and rejects sides on non-product tiers. |
| `0005_open_facts.sql` | The memory suite writes open-ended unsuperseded facts and tests that supersession sets the previous fact's end. |
| `0006_memory_hardening.sql` | Migration succeeds and restores forced RLS. New-write isolation tests passed. Existing ambiguous audiences remain a blocker (B1). |
| `0007_connectors_check.sql` | Repairs null discriminators using `provider`, installs an explicit non-null equality check, and restores forced RLS. The PostgreSQL inventory test at `crates/zack-core/tests/migrations.rs:18–48` accepted matching configs and rejected null, absent and mismatched types. |
| `2efea02` | Fresh batch rollback, one-frame success, compact discovery, startup sweep, CLI import and a real handoff to a child passed. Legacy apply receipt handling and GitHub's live authority are B7/B8. |
| `0b54ab6` | All nine live-PostgreSQL race, convergence and canary probes passed. Convergence leaves the intermediate frame integrity issue B5 open. |
| `6e45b65` | Mobile change is a class and stylesheet adjustment. Approval HTML regression tests, including the scriptless page bounds and oversize review guard, passed. I used the earlier 390×844 and 320 px viewport review as layout evidence. B4 sits in shared decision loading. |
| `b7c86b0` | Desktop tests cover bare discovery, clean Demo, explicit scenes and proof-signed Add key. The normal worker and client paths show B11/B12. |
| `e73ade8` | Namespace help, compact names output, stdio versioning, export digest and pre-existing symlink tests passed. B9 covers concurrent path replacement. |
| `9189dac` | E2E `Login { profile: None }` initializes the direct-login fixture. The fresh desktop replica hydrates and follows the actual server. |

## Acceptable limits and deployment gates

- Windows CLI support and the Slack OAuth token exchange belong in the existing backlog. The signed Slack intake and deduplication tests passed.
- Railway cutover still requires the production-data rehearsal, PostgreSQL 18 CI and monitor compatibility checks in `docs/DEPLOY.md:7–13`. Local PostgreSQL 18 tests are evidence for the code gate. Production data, the actual proxy boundary and Railway deployment were outside this review. A runtime deployment must set `ZACK_WORKSPACE_ID`, as the documented single-workspace sweep requires it.
- Desktop currently depends on another CLI process to renew its saved access token. The live profile and Add key tests cover fresh credentials. A desktop-only session after credentials expire, with no CLI listener running, remains a lifecycle backlog item, separate from the identity and transport release blockers.

## Checks run

- `cargo fmt --all --check` and the frozen fixture check passed. The tool catalogs and base skill matched the contract at 2,866, 830 and 847 bytes.
- `cargo test --locked --offline --workspace --no-fail-fast` passed on a new loopback-only `pgvector:pg18` database, with 330 passed and zero failures or ignored tests. The exact commit was built from an archive in a temporary directory.
- `cargo test --locked --offline -p zack-cli --features migration --test migrate_v1` passed its one live import test. `cargo clippy --locked --offline --workspace --all-targets -- -D warnings` passed with zero warnings.
- The prior blind agent dogfood result was supplied with the brief. I did not repeat blind model runs or the live phone/desktop visual walkthrough. No checkout file other than this report was edited.

VERDICT: REQUEST_CHANGES
