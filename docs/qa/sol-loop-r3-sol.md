# Zack v2 Final Release Gate · Round 3

Reviewed `869d238..4a791e7`. **0 P0, 4 blocking P1.**

| ID | Disposition | Evidence |
|---|---|---|
| B3 | Open · P1 | The selector binds approval to the current immutable revision, limits exported facts to human authors with approved provenance, and omits evidence notes and quotes from the output. The [approval regex](../../crates/zack-memory/src/export.rs#L74) can still accept a line inside a multiline YAML value without a top-level opt-in. |
| B4 | Closed | The [answer](../../crates/zack-core/src/requests.rs#L1645) and [auto-releasing claim](../../crates/zack-core/src/requests.rs#L1559) check linked-issue access under the [workspace write lock](../../crates/zack-core/src/lib.rs#L205). The [guard](../../crates/zack-core/src/requests.rs#L170) preserves standalone key approval. |
| B5 | Open · P1 | The [sealed graph projection](../../crates/zack-core/src/sync.rs#L1742) keeps an earlier frame at its commit and [legacy history expires](../../crates/zack-core/src/sync.rs#L2162). Later commits that change backlinks can advance the replica cursor without updating the page. |
| B8 | Open · P1 | The [locked authority check](../../crates/zack-server/src/webhooks.rs#L617) skips superseded and legacy steps across commits. [Binding lookup](../../crates/zack-server/src/webhooks.rs#L409) leaves same-commit binding comments unordered. |
| B9 | Closed | [Root setup](../../crates/zack-cli/src/dir.rs#L167) walks descriptors from `/`, validates ownership and modes, rejects symlinks, and creates missing components relative to their verified parents. [Export](../../crates/zack-cli/src/export.rs#L16) uses the returned descriptor. |
| B11 | Open · P1 | [Legacy edits](../../crates/zack-app/src/store.rs#L146) surface for read-only inspection through [`--unsent`](../../crates/zack-app/src/app.rs#L220). [Credential admission](../../crates/zack-app/src/sync.rs#L251) can accept an opaque token from another installation of the same actor, and a rejected replacement proof can leave the old view open. |

## Blocking findings

- **B3 · Require an actual YAML opt-in.** YAML allows column-zero continuation lines inside quoted and flow values. The selector scans the raw frontmatter for a matching line without determining whether it belongs to a value. A human-authored workspace revision with no top-level portable flag can therefore be included in the exported bundle. Require a unique top-level boolean flag in valid frontmatter and omit ambiguous input. [Selector](../../crates/zack-memory/src/export.rs#L66)
- **B5 · Deliver the graph change in the frame that made it.** A sealed page upsert followed by a public incoming `graph.link` leaves the page's backlinks at the earlier revision even when both commits are pulled together. The second frame touches only the edge, while a snapshot includes the new backlink. The desktop reads backlinks from the page row, and the convergence test skips page rows. Enqueue affected page graph upserts with the originating change or supply equivalent graph deltas. [Producer](../../crates/zack-core/src/sync.rs#L664) · [Desktop projection](../../crates/zack-app/src/sync.rs#L1639) · [Convergence test](../../crates/zack-core/tests/core_flows.rs#L3410)
- **B8 · Resolve the latest binding within a batch.** Two binding comments for the same PR and issue in one batch reuse the link ID and share a sync sequence. The lookup can return the first comment, and both planning and retry can treat it as current and record it as transition evidence. Select the effective binding by intra-commit operation order as well as sequence. [Binding lookup](../../crates/zack-server/src/webhooks.rs#L409) · [Batch staging order](../../crates/zack-core/src/sync.rs#L227)
- **B11 · Verify the connection that authenticated the request.** For a supported opaque API token, `prime` returns the actor and `directory` lists all live connections of that actor. With both installations live, the desktop can bless the wrong token, publish cached rows, and send queued writes under that token's installation. Separately, an authentication error from a replacement installation proof reaches the status-message path and leaves the active view open. Check the authenticated workspace, actor and connection directly, and clear the active view on definitive credential rejection. [Confirmation](../../crates/zack-app/src/sync.rs#L251) · [Directory targets](../../crates/zack-core/src/auth.rs#L84) · [Error path](../../crates/zack-app/src/sync.rs#L538)

## Verification

Reviewed the pinned diff, adjacent call paths, and regression assertions. `git diff --check 869d238..4a791e7` passed. The reported 369 workspace tests, migration suite, fmt, strict Clippy and lab cycle (68 checks, 9 planted faults) are supplied gate results. The review did not rerun those suites.

VERDICT: REQUEST_CHANGES
