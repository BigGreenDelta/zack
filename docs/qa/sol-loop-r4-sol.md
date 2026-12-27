# Zack v2 Final Release Gate · Round 4

Reviewed `4a791e7..867a4f7`. **0 P0, 2 blocking P1 items, 1 P2 item.**

| ID | Disposition | Result |
|---|---|---|
| B3 | Partial · P2 | The multiline false opt-in is fixed. Malformed mappings still pass. |
| B5 | Open · P1 | The direct backlink case is fixed. Some deltas still diverge from a fresh snapshot. |
| B8 | Closed | [Binding lookup](../../crates/zack-server/src/webhooks.rs#L416) uses the requested order. [Planning](../../crates/zack-server/src/webhooks.rs#L358) and [retry](../../crates/zack-server/src/webhooks.rs#L633) share it. The [batch test](../../crates/zack-server/tests/server_flows.rs#L3548) reverses event order with equal timestamps. |
| B11 | Open · P1 | [Whoami](../../crates/zack-server/src/auth.rs#L52) and [confirmation](../../crates/zack-app/src/sync.rs#L254) check the authenticated identity. Old cache proofs and some credential rejections still bypass the lock. |

## Blocking findings

**B11 · Require a current proof before opening an upgraded cache.** At `4a791e7`, an opaque token for connection B could pass the directory check for A and persist B's token hash in A's checkpoint. [Store initialization](../../crates/zack-app/src/store.rs#L57) preserves that value. [Startup](../../crates/zack-app/src/sync.rs#L539) publishes A's rows for B before asking whoami, indefinitely offline. An in-memory SQLite check with the two revisions' actual queries confirmed the match. Version the proof, require one successful confirmation and pull for legacy checkpoints, and preserve pending edits. Test an offline upgrade with this mismatched proof.

[Reply handling](../../crates/zack-app/src/sync.rs#L868) also decodes JSON before classifying HTTP status. An empty 401 becomes a transient failure and leaves an open window readable. [Flush](../../crates/zack-app/src/sync.rs#L723) moves a 403 to conflicts and [key save](../../crates/zack-app/src/sync.rs#L775) only reports it. Handle definitive rejection before publishing or settling edits, including [a failed pull after a successful flush](../../crates/zack-app/src/sync.rs#L594). Distinguish an operation-only permission denial from lost workspace access.

**B5 · Deliver the final graph state.** The new [convergence helper](../../crates/zack-core/tests/core_flows.rs#L3451) compares entire page rows. Add these cases.

- In one batch, add, remove and re-add the same `graph.link` with expected revisions 0, 1 and 0. [Revival reuses the ID](../../crates/zack-memory/src/graph.rs#L153). [Sealing](../../crates/zack-core/src/sync.rs#L406) merges the final upsert into the first but retains the intervening removal. [Replay](../../crates/zack-core/src/sync.rs#L2001) emits revision 3 followed by removal at revision 2. [SQLite deletes the edge](../../crates/zack-app/src/store.rs#L318) while its page still shows the backlink. Coalesce each record to its final state for each audience.
- Put page `b` in project `p` and write `[[p:b]] [[c]] [[b]]` on a page outside it. Rename `p` to `q`. [Resolution in document order](../../crates/zack-memory/src/links.rs#L329) changes the source's links from `[b,c]` to `[c,b]`. The same two edges survive, so [comparison](../../crates/zack-core/src/backlinks.rs#L132) skips them and [the rename fallback](../../crates/zack-core/src/backlinks.rs#L230) excludes the source. Refresh affected source pages even when only order changes.
- An R3 edge-only frame still [passes the seal check](../../crates/zack-core/src/sync.rs#L1972) because it contains no page touch to validate. Establish a snapshot boundary on upgrade for replicas that can replay or already applied incomplete history.

## Remaining validation gap

**B3 · Reject duplicate mapping keys at every depth.** [Approval and cutting](../../crates/zack-memory/src/export.rs#L765) use the immutable revision and character offsets in the same read transaction. The [name set](../../crates/zack-memory/src/export.rs#L302) covers only the root and [flow parsing](../../crates/zack-memory/src/export.rs#L491) tracks no names. The isolated Rust parser returned a cut for both `meta: {x: 1, x: 2}` and the equivalent nested block followed by `portable: true`. It also accepted duplicate root keys `a''b` and `"a''b"` because [key decoding](../../crates/zack-memory/src/export.rs#L353) collapses doubled apostrophes inside double quotes. Reject these malformed inputs. Each still had an explicit root flag, so the R3 disclosure case was not reproduced.

## Verification

`git diff --check 4a791e7..867a4f7` passed. Reviewed code and regression assertions, ran isolated in-memory Rust and SQLite probes, and traced graph cases statically. The supplied fmt, Clippy, 387 workspace tests, 69 migration tests and lab cycle (68 checks, 9 planted checks, zero leftovers) were not rerun.

VERDICT: REQUEST_CHANGES
