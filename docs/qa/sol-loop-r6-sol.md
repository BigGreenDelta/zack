# Zack v2 Final Release Gate · Round 6

Reviewed `65cf955..b38b1c7` against [Round 5](sol-loop-r5-sol.md). **0 P0, 1 remaining blocking P1, 2 P2 findings.** No new P0 or P1 regression found.

## B11 · Partial · P1 on upgrade from R5

For missing or unversioned proofs, [pull](../../crates/zack-app/src/sync.rs#L878) forces a snapshot. It rejects `{}`, deltas on any page, changed epochs or commits, and interrupted snapshots. Only a final page at the pinned commit reaches [transactional replacement](../../crates/zack-app/src/store.rs#L316), then [show](../../crates/zack-app/src/sync.rs#L634). The [failure](../../crates/zack-app/src/sync/tests.rs#L1929) and [success](../../crates/zack-app/src/sync/tests.rs#L2019) tests cover offline restart.

**An existing R5 proof still opens the wrong rows.** Start with issue 99 from B in A's cache. At `65cf955`, the R5 reproduction leaves that row in place and writes A's `whoami-v2:` proof. R6 keeps the [same proof format](../../crates/zack-app/src/sync.rs#L91). [Startup](../../crates/zack-app/src/sync.rs#L576) matches it and publishes before the first network call, even offline. In-memory SQLite replay of both revisions' queries confirmed ownership and proof matches with issue 99 still present at both 0/0 (empty response) and 7/1 (unexpected delta). A nonzero checkpoint also permits continued deltas.

This requires a cache previously opened by the affected build. I could not establish whether any shipped. Version the proof again or persist a separate marker for successful validated replacement. Test both R5 checkpoints offline, then require a fresh snapshot while retaining pending edits.

### B11 · P2 · Incomplete wire validation

[Page parsing](../../crates/zack-app/src/sync.rs#L969) ignores a cursor on a final page and accepts nonzero `through` on intermediate snapshots. It parses and discards frame sequences. From `since=4`, a frame at 8 on a delta ending at 7 can be [applied](../../crates/zack-app/src/sync.rs#L934) with checkpoint 7. [Row and removal IDs](../../crates/zack-app/src/store.rs#L94) accept any nonempty string, so a malformed removal can miss its row while the checkpoint advances. Enforce [page and frame invariants](../CONNECTOR_SPEC.md#delta-pagination) and protocol IDs before writing. Allow gaps for invisible frames. These cases do not reproduce the original legacy-row publication on a fresh R6 pull.

## B3 · Partial · P2

The isolated Rust parser rejected the R5 NBSP, numeric duplicate and escaped-pair cases. With a separate root `portable: true`, it still accepted each of these lines individually.

- `meta: {?x: 1, x: 2}` — both keys compose as `x`.
- `meta: {?11: 1, ?0xB: 2}` — both keys resolve to integer 11.
- `items: [?"\x78": 1]` — the escaped key resolves to `x`.

PyYAML 6.0.1 SafeLoader and CSafeLoader agree. [plain_start](../../crates/zack-memory/src/export.rs#L477) treats leading `?` as text in flow collections, so [key_name](../../crates/zack-memory/src/export.rs#L613) receives the indicator as part of the spelling. Reject unquoted leading `?` in flow entries. Preserve quoted `"?x"` and block `?c: d`. I found no false root opt-in.

## Verification

`git diff --check` passed. Reviewed the pinned diff, tests, server, protocol, SQLite and publication paths. Ran isolated Rust parser probes, YAML comparisons and in-memory SQL checks. Traced the worker statically. The supplied fmt, Clippy, workspace, migration and lab results were not rerun.

VERDICT: REQUEST_CHANGES
