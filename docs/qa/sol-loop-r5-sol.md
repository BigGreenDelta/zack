# Zack v2 Final Release Gate · Round 5

Reviewed `867a4f7..65cf955` against [Round 4](sol-loop-r4-sol.md). **0 P0, 1 blocking P1, 1 P2.**

| ID | Disposition | Result |
|---|---|---|
| B11 | Partial · P1 | Old proofs stay closed offline. An unexpected successful HTTP response can still open the old replica without replacing it. |
| B5 | Closed | The final edge state, ordered page links and upgrade boundary address all three R4 cases. |
| B3 | Partial · P2 | The R4 duplicates and apostrophe cases pass. Some equivalent keys still compare as distinct. |

## B11 · Require a complete snapshot before trusting legacy rows

Start with the [upgrade fixture](../../crates/zack-app/src/sync/tests.rs#L1710), including issue 99 served only to B. Confirm A via whoami. Return HTTP 200 with `{}` for A's first `since=0` pull. This is a malformed response that the current core server would not normally send.

[Pull](../../crates/zack-app/src/sync.rs#L891) treats any missing or unexpected mode as a delta. Missing frames become an empty list and missing `more` becomes false. [Apply](../../crates/zack-app/src/store.rs#L311) keeps issue 99 and advances the checkpoint to zero. The resulting `Ok(false)` makes [round](../../crates/zack-app/src/sync.rs#L630) call [show](../../crates/zack-app/src/sync.rs#L523), which writes A's `whoami-v2:` proof and publishes B's row. A subsequent offline start trusts it too. An unexpected delta on any snapshot page has the same problem.

Require snapshot mode and valid page fields throughout a full pull. Allow proof and publication only after the final replacement commits. Test both responses above and an interrupted multi-page snapshot. Assert no publication or new proof, including after offline restart.

[Status handling](../../crates/zack-app/src/sync.rs#L938), 403 rechecks for [queued writes](../../crates/zack-app/src/sync.rs#L776) and [key saves](../../crates/zack-app/src/sync.rs#L836), and the [post-flush and reset refusal paths](../../crates/zack-app/src/sync/tests.rs#L1640) cover the stated rejection cases.

## B3 · Preserve significant YAML key characters

With an explicit root `portable: true`, the isolated parser returned a cut for `meta: {x<NBSP>: 1, "x<NBSP>": 2}` and its block equivalent. Substitute a literal U+00A0 for each `<NBSP>`. PyYAML composed two identical string keys. [key_name](../../crates/zack-memory/src/export.rs#L201) uses Unicode `trim_end()`, stripping that character only from the plain spelling. Trim only YAML separation characters or reject ambiguous keys. The parser also accepted `meta: {11: 1, 0xB: 2}`, which PyYAML resolves to one integer key, and [implicit flow pairs](../../crates/zack-memory/src/export.rs#L519) such as `items: ["\x78": 1]` skip the escaped-key check. Reject unsupported key forms consistently. These cases still require an explicit root flag.

## B5 · Closed

[Coalescing](../../crates/zack-core/src/sync.rs#L116) retains earlier removal audiences. [Replay](../../crates/zack-core/src/sync.rs#L2106) emits the visible final version or the applicable removal. [Per-reader comparisons](../../crates/zack-core/src/backlinks.rs#L185) cover name and project changes, including undo and accepted page proposals. [Delta checks](../../crates/zack-core/src/sync.rs#L2337) validate the preceding and replayed frames. The [snapshot boundary](../../crates/zack-core/src/sync.rs#L521) rechecks under the workspace lock before committing one marked empty frame.

## Verification

`git diff --check` passed. Reviewed the pinned diff, adjacent paths and regression assertions. Ran isolated Rust probes for the parser and 55,986 single-record touch sequences, compared YAML keys with PyYAML, and checked row retention with the store's SQL in memory. The malformed HTTP path was traced statically. The supplied fmt, Clippy, 398 workspace tests, 69 migration tests and lab cycle were not rerun.

VERDICT: REQUEST_CHANGES
