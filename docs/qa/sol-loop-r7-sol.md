# Zack v2 Final Release Gate · Round 7

Reviewed `b38b1c7..06a7fd1` against [Round 6](sol-loop-r6-sol.md). **0 P0, 0 blocking P1, 1 remaining P2.** No new P0 or P1 regression found.

## B11 · P2 · One contradictory delta still advances SQLite

From `since=4`, send a delta with frame 6, `through=7`, `high_water=7`, `more=true` and a nonempty cursor. [The parser](../../crates/zack-app/src/sync.rs#L1015) accepts equality. [The worker](../../crates/zack-app/src/sync.rs#L943) commits through 7 before requesting the continuation. If that continuation contains a removal at 7, it is rejected as already scanned. Retries start after 7 and miss the removal.

[The contract](../CONNECTOR_SPEC.md#L63) says `more` means unscanned commits remain. [The current server](../../crates/zack-core/src/sync.rs#L2350) requires an extra commit to set it, so this needs a malformed response. Require `since < through && through < high_water` on intermediate deltas. Test rejection before any write. Give the [existing retry fixture](../../crates/zack-app/src/sync/tests.rs#L2247) a higher pinned end than its first page's 7.

The other R6 wire cases pass review. The client checks final cursors, snapshot boundaries, exclusive payloads, page continuity, epoch, pinned high water and ordered frames with visibility gaps. [Rows and removals](../../crates/zack-app/src/store.rs#L100) parse UUIDs and normalize valid spellings to the same SQLite key.

## B11 · P1 · Closed

[Startup](../../crates/zack-app/src/sync.rs#L579) rejects both R5 proofs at 0/0 and 7/1. After identity confirmation, [pull](../../crates/zack-app/src/sync.rs#L881) forces zero and stages the full snapshot. Only successful replacement reaches [proof and publication](../../crates/zack-app/src/sync.rs#L637) for an unproven cache. The [upgrade test](../../crates/zack-app/src/sync/tests.rs#L2077) covers offline restarts, retained edits, removal of issue 99 and subsequent offline access with v3.

## B3 · P2 · Closed

[Flow parsing](../../crates/zack-memory/src/export.rs#L478) rejects leading unquoted `?` in maps and sequences, including nested entries. Both quoted spellings and block `?c: d` remain valid.

## Verification

`git diff --check` passed. Ran four isolated Rust front matter tests, 292 additional cases, PyYAML 6.0.1 checks with both loaders, an isolated Rust check of the delta boundary and in-memory SQLite upgrade checks. Traced the worker statically. The supplied workspace, migration, lint, lab and exhaustive YAML runs were not repeated.

VERDICT: REQUEST_CHANGES
