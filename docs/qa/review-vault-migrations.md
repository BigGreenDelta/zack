# Review: `zack-vault` and migrations 0001 to 0005

Reviewer: Claude Opus 5.6, 2026-12-27. Base commit `2dade12`. `crates/zack-vault` and `migrations/` had no local changes. Other crates were being edited during the review, so line numbers outside the vault may move.

**Result: no P0, three P1, thirteen P2.** I found no way for an agent to read a secret without a human grant, no double read of a one-use secret, and no cross-tenant read under the runtime login.

## How this was checked

- All five migrations applied to a fresh `pgvector/pgvector:pg17` container. Constraints, grants and indexes were read back from the catalog.
- The existing vault tests ran from a copy, as `zack_app` (a non-owner member of `zack_runtime`, so row security applied): 13 flow tests, 4 property tests and the Node vector test all pass.
- Six extra probes ran against the same database. Findings marked **reproduced** come from a probe or a direct SQL statement. The others are from reading the code.
- No suggested fix has been applied or tested.

## P1

### P1-1. A key card cannot be rejected after rotation or a disconnect (reproduced)

`crates/zack-vault/src/leases.rs:462-495`

`grant` runs every approval precondition before it looks at `input.decision`: caller visibility (464), live caller and target connections (483-484) and current versions (485). A rejection therefore fails for the same reasons as an approval.

Scenario: an agent requests `service/TOKEN` v1. The owner rotates the key to v2. The approver presses Reject.

| Situation | Result of `decision: reject` |
|---|---|
| Key rotated after the request | `KeyChanged` |
| Target connection revoked | `TargetMismatch` |

In the first case the approval page says "A key was replaced since this request. Reject it and ask for a new one." (`crates/zack-server/src/html.rs:1229`), which cannot work. The approver cannot use `request.stop` either, because only the requester or the requester's owner may stop (`crates/zack-proto/src/fsm/request.rs:127`). The card stays for up to 24 h. The architecture puts no such guard on `pending → rejected`. No access is released.

Minimal fix: keep the human, approver, revision, state, target and minutes checks for both decisions. Run `p.visible(caller.actor)`, both `connection(...)` calls and `current(...)` only for `Review::Approve`. Add a test for each row above.

### P1-2. Unread one-use credentials stay decryptable after they expire (reproduced)

`crates/zack-vault/src/one_use.rs:147-149`, `migrations/0001_init.sql:697-698`, `crates/zack-core/src/sweep.rs:37-50`

`receive` returns `Expired` and leaves `wrapped_dek` and `ciphertext` in place. The schema ties erasure to `consumed_at` or `revoked_at`, so an expired row can legally keep both. Cleanup depends on the sweep, and that does not work yet:

1. `run_sweep_once` appeared while I was reviewing. Nothing calls it yet.
2. It lists workspaces without setting `zack.workspace_id`. `docs/DEPLOY.md:41` requires a runtime login that is subject to row security. With one overdue credential in the database, a reduced version of that query (the one-use condition only) found 1 workspace as the owner and **0 as `zack_app`**. The sweep would report success and erase nothing.

Scenario: a credential is delivered and the requester never fetches it. The one-hour limit passes. Months later the row and every backup still hold the envelope, and anyone with the root key can open it.

Minimal fix: list workspaces through a narrow `SECURITY DEFINER` function that returns IDs only, or through a separate maintenance login. Then set the scope per workspace, as `sweep_workspace` already does. Call it on startup and hourly. Test it as `zack_app`, not as a superuser.

### P1-3. The vault root cannot be rotated

`crates/zack-server/src/main.rs:30`, `crates/zack-vault/src/crypto.rs:67-81`, `crates/zack-vault/src/lib.rs:10-22`

The envelope format supports epochs, but nothing uses them:

- The server always builds `VaultRoot::new(1, bytes)` and never fills `previous_keys`.
- No function rewraps a DEK. The architecture requires transactional rewrapping and verification before an old epoch is retired.

Scenario: the root leaks and the operator replaces `ZACK_REQUEST_SECRET_KEY`. New rows are again written as epoch 1. Old rows also say epoch 1, so the new key is chosen for them and every stored secret fails to open. If someone sets a new secret before noticing, epoch 1 then covers two different roots and the column no longer tells them apart.

Minimal fix: configure the current epoch and the previous roots explicitly. Refuse to start if stored rows use an unknown epoch, or if a known row does not open. Add `rewrap(tx, root, ...)` for `secret_versions` and `one_use_secrets` that updates only `key_epoch`, `salt`, `wrapping_nonce` and `wrapped_dek`. `docs/DEPLOY.md:13` already lists the missing previous key as a blocker for reading v1 values. This is the same gap for v2 values.

## P2

### P2-1. The vault ignores a disabled owner (reproduced in the crate)

`crates/zack-vault/src/lib.rs:82-85`. `check_connection` tests the actor but not the agent's owner. `Viewer::load` in core tests both. With the owner disabled, direct crate calls to `store::list` and `leases::redeem` still succeed for the agent. Over HTTP the caller is stopped by the session check and by `Viewer::load`. The **target** of a grant and the **root target** of a child lease only pass through the vault check, so they are not covered.
Fix: join the owner and require `a.kind='human' OR (o.enabled AND o.archived_at IS NULL)`.

### P2-2. The owner of one key cannot revoke a multi-key lease (reproduced)

`crates/zack-vault/src/leases.rs:697-702`. `revoke` needs owner or approver rights on **all** keys. If a batch covers A's and B's collections, A gets `Forbidden` when trying to end access to A's own secret. Rotating the key does end the lease, but that needs a new value.
Fix: use `any` instead of `all` for revocation. Ending access should need less authority than granting it.

### P2-3. One admin can plant an SSH key and verify it (reproduced)

`crates/zack-vault/src/ssh.rs:46-49`. An admin may register an unverified key for someone else, then confirm that same key in a second call. The architecture asks for a separate human to confirm. Nothing consumes verified keys for access today, so the effect is a false "verified" mark. An agent cannot do this.
Fix: let only the actor, or the agent's owner, register a key. Otherwise store who registered it and reject `verified_by = registered_by`.

### P2-4. `key.request` accepts another person's private issue (reproduced)

`crates/zack-vault/src/leases.rs:388` and `:409`, called without a check at `crates/zack-core/src/lib.rs:274-283`. An agent attached a private issue it cannot see. An unknown ID fails the foreign key and returns `Unavailable`, so the two answers also reveal whether an ID exists. IDs are random UUIDs, which limits the practical risk.
Fix: check visibility in core before calling the vault and return `NotFound` in both cases.

### P2-5. 8 h and 24 h leases contradict both contracts

`migrations/0003_alignments.sql:3` and `Minutes` in `zack-proto` allow 480 and 1440. `docs/API_CONTRACT.md:174` and the lease table in `docs/ARCHITECTURE.md` allow 15, 30 and 60 only. `extend` can add 24 h repeatedly without a cap, each time with human approval.
Fix: decide which is right. Either correct both documents or restore the check and the enum.

### P2-6. Consumed ciphertext remains in the table file until vacuum (reproduced)

`crates/zack-vault/src/one_use.rs:164-169`. After the erasing `UPDATE`, `pageinspect` still found the old wrapped DEK and ciphertext in the heap page. They were gone after `VACUUM`. WAL and backups can keep them longer. SQL clients cannot read them, but someone with the files and the root can.
Fix: set aggressive autovacuum on `one_use_secrets` and document the WAL and backup retention. Do not describe consumption as immediate physical erasure.

### P2-7. Nothing checks that row security applies to the server

`migrations/0002_rls.sql:23-25`, `crates/zack-server/src/main.rs:78-93`. The migration checks `zack_runtime`, not the login the server uses. `DATABASE_URL` may be a superuser, and then every policy is ignored (reproduced: a superuser scoped to another workspace still saw the row). The vault queries filter by workspace themselves, so this removes the second barrier only. `zack_current_actor()` is not used by any policy, so row security separates tenants but not private records inside a tenant.
Fix: outside development mode, refuse to start if the current role is a superuser, has `BYPASSRLS` or owns the tables.

### P2-8. `connectors` accepts a null config type (reproduced)

`migrations/0001_init.sql:712`. This is the same three-valued logic trap as `memory_facts_check1`, in the permissive direction. For `{"type": null}` the key exists, `->>` returns NULL, and `TRUE AND NULL` passes the check. The insert succeeded.
Fix: `CHECK ((config->>'type') IS NOT DISTINCT FROM provider)`.

### P2-9. A claimant connection can point to nothing (reproduced)

`migrations/0001_init.sql:378`. The composite foreign key uses `MATCH SIMPLE`. If `claimed_by` is NULL, `claimant_connection_id` is not checked at all, and a random UUID was accepted. `store_one_use` compares both columns, so this does not release a credential.
Fix: `CHECK ((claimed_by IS NULL) = (claimant_connection_id IS NULL))`, after confirming that imported v1 rows satisfy it.

### P2-10. Lease state and `revoked_at` can disagree (reproduced)

`migrations/0001_init.sql:667-668`. `state='revoked'` with a NULL `revoked_at` was accepted. The opposite mismatch is also legal. The vault treats either signal as revoked, so it fails closed, but other readers have to repeat that logic.
Fix: `CHECK ((state='revoked') = (revoked_at IS NOT NULL))`.

### P2-11. The runtime role can rewrite records that should be permanent

`migrations/0002_rls.sql:75-83`. `zack_runtime` holds `UPDATE` and `DELETE` on `secret_versions`, `operation_receipts` and `sync_log`. The architecture calls ciphertext immutable and requires receipt tombstones for the life of the connection. A deleted receipt lets an old idempotency key run again. For `key.request` the constraint on `key_batches` still blocks that.
Fix: revoke `DELETE` on `secret_versions` and `operation_receipts`. Limit `UPDATE` on `secret_versions` to the four rewrap columns. Check what pruning needs before restricting `sync_log`.

### P2-12. Missing indexes on revocation and expiry paths

`migrations/0001_init.sql:672-674`. No index serves these queries:

- `refs @> ...` on rotation (`crates/zack-vault/src/store.rs:393-398`)
- `target_actor_id` on membership removal (`store.rs:284-291`)
- `target_connection_id` on disconnect (`crates/zack-server/src/oauth.rs`)
- `one_use_secrets.expires_at` in the sweep

Each scans the table while the workspace row is locked.
Fix: add partial indexes on active leases for both target columns, a partial GIN index on `refs`, and `one_use_secrets(expires_at) WHERE wrapped_dek IS NOT NULL`.

### P2-13. The raw root is reused as an HMAC key

`crates/zack-vault/src/store.rs:33`, `crates/zack-vault/src/leases.rs:304` and `:326`. The root feeds HKDF for wrapping keys and is also the direct HMAC key for list cursors and request digests. v1 used the same value directly as an AES-GCM key. I found no collision between these uses, so this is hygiene and not a known attack.
Fix: derive one key per purpose with HKDF. Keep accepting the old digest while existing receipts are live.

## Checklist answers

| Question | Answer |
|---|---|
| Fresh nonces | Yes. Separate 96-bit OS-random nonces, a fresh 32-byte salt and a fresh DEK per value |
| Ambiguous AAD or HKDF info | No. Every field has a 64-bit length prefix, UUIDs and integers have fixed size |
| Zeroizing on error paths | Plaintext buffers and DEKs are in `Zeroizing`. `ring` does not promise to wipe its own key objects |
| Error oracle | Authentication failures all return `Forbidden`. An unknown epoch returns `Unavailable`, which reveals no secret |
| v1 format | Matches v1 `sealed.ts` and `key-values.ts`. I regenerated both test vectors with Node and they are identical. The previous KEK is tried only for the DEK, as in v1. The 8192-byte limit matches |
| Agent approves its own batch or extends a lease | No. Both require `kind='human'` and approver rights on every key |
| Agent verifies an SSH key | No. See P2-3 for admins |
| Child outlives its root, a revocation or a rotation | No. Redeem locks the root, checks it and the current versions, and uses the earlier expiry |
| Wrong connection of the same actor | `TargetMismatch`, checked before any lease status is revealed |
| One-use value read twice | No. The row lock and `consumed_at` allow one winner. Core commits before it replies |
| One-use ciphertext left behind | Erased when consumed or stopped. Not when expired (P1-2). See also P2-6 |
| Duplicate cards or changed parameters | No. An advisory lock, the unique constraint and a keyed digest over refs, target, minutes, reason and issue |
| Secret bytes in `Debug`, errors, `Batch`, `Lease`, `KeyMeta` or `requests` | None found. `reason` is free text, so a caller could paste a secret there |
| Forced row security | Enabled and forced on all 43 application tables, with `USING` and `WITH CHECK` |
| `memory_facts_check1` | Fixed correctly by 0005. The same kind of error in `projects.side` is fixed by 0004 |

## Outside this scope, not tested

`key.grant` relies on `actors.kind='human'` and does not know which channel the call used. Imported `zk_` tokens receive all scopes (`crates/zack-server/src/auth.rs`). An agent process that holds a person's token could probably approve its own request with it. Check this before v1 tokens are imported.

VERDICT: REQUEST_CHANGES
