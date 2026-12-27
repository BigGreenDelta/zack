# Zack Core security and correctness review

## P1

### Linked key approval can commit before the handoff is released

[requests.rs:39](/home/leo/zack-v2/crates/zack-core/src/requests.rs:39) treats a batch linked to an open or pending-release handoff as part of the handoff decision. [requests.rs:1442](/home/leo/zack-v2/crates/zack-core/src/requests.rs:1442) checks and grants that batch in the release transaction. The standalone `key.grant` route at [lib.rs:315](/home/leo/zack-v2/crates/zack-core/src/lib.rs:315) bypasses the handoff check. Its [vault grant handler](/home/leo/zack-v2/crates/zack-vault/src/leases.rs:476) checks collection approval and batch bindings, then grants a lease without reading the parent. A collection approver can therefore complete the key decision while the receiving owner still has a pending handoff. A later handoff rejection calls `close(..., false)` at [requests.rs:1503](/home/leo/zack-v2/crates/zack-core/src/requests.rs:1503), which leaves the separately approved lease active. This breaks the single-decision flow asserted in [core_flows.rs:1257](/home/leo/zack-v2/crates/zack-core/tests/core_flows.rs:1257).

Minimal fix. Under the workspace lock, reject standalone decisions on batches belonging to an open or pending-release handoff. Keep the grant callable from the receiving owner's atomic release path.

### Presence reveals private issue IDs in directory and sync

[auth.rs:23](/home/leo/zack-v2/crates/zack-core/src/auth.rs:23) loads sessions without the reader's issue scope and [auth.rs:50](/home/leo/zack-v2/crates/zack-core/src/auth.rs:50) returns the raw issue ID. The heartbeat checks the writer's visibility at [auth.rs:174](/home/leo/zack-v2/crates/zack-core/src/auth.rs:174). Directory attaches all returned sessions at [auth.rs:113](/home/leo/zack-v2/crates/zack-core/src/auth.rs:113), and [sync.rs:846](/home/leo/zack-v2/crates/zack-core/src/sync.rs:846) uses the same unfiltered projection. When an owner records activity on a private issue, another workspace member sees the issue ID and who is working on it. [Architecture § Commit, visibility and sync](/home/leo/zack-v2/docs/ARCHITECTURE.md:75) requires derived records to inherit scope.

Minimal fix. Pass the reader into the shared session projection and omit the issue field unless the reader can currently see it. Use the same projection for directory, sync and heartbeat receipts.

### Audit history retains access to newly private records and evidence

[audit.rs:33](/home/leo/zack-v2/crates/zack-core/src/audit.rs:33) checks the stored audience and current visibility of issue, comment, page and fact-parent subjects. Earlier workspace-visible view edits remain readable after a view becomes private because `saved_view` has no current-scope predicate. Likewise, issue history contains proof quotes from [issues.rs:58](/home/leo/zack-v2/crates/zack-core/src/issues.rs:58) and [issues.rs:807](/home/leo/zack-v2/crates/zack-core/src/issues.rs:807), while its subject names the issue alone. A citation on a still-shared issue or comment can continue exposing a quote after the cited source is made private. [sync.rs:1151](/home/leo/zack-v2/crates/zack-core/src/sync.rs:1151) also returns event IDs using only the original audience, even for events filtered by `event.list`.

Minimal fix. Persist canonical authorization dependencies for subjects and embedded evidence, including both sides of audited changes. Apply current scope and original audience together to event lists, undo lookups, and sync event IDs. Redact citations in public comment projections at [issues.rs:152](/home/leo/zack-v2/crates/zack-core/src/issues.rs:152) when their sources become private. [Architecture § Commit, visibility and sync](/home/leo/zack-v2/docs/ARCHITECTURE.md:74)

### Publishing a private page exposes its previous private title

[sync.rs:463](/home/leo/zack-v2/crates/zack-core/src/sync.rs:463) creates a page event using the audience after the save and includes the diff against the prior title and slug from [sync.rs:395](/home/leo/zack-v2/crates/zack-core/src/sync.rs:395). Publishing a private page with a new title makes the previous private title available in workspace audit history. The same disclosure applies to the prior slug when it changes in the publication transaction.

Minimal fix. Use the intersection of the old and new page audiences for the audit diff, as [issues.rs:810](/home/leo/zack-v2/crates/zack-core/src/issues.rs:810) does for issues. Project the published page independently.

### Request detail can outlive the linked issue's authorization

[requests.rs:130](/home/leo/zack-v2/crates/zack-core/src/requests.rs:130) grants full detail to a named target based on identity alone. [requests.rs:540](/home/leo/zack-v2/crates/zack-core/src/requests.rs:540) checks linked issue visibility only for the ID field, then uses the broader result for the body and card. A named handoff target who cannot read the linked private issue receives its handoff detail before release. An ask that originally passed the recipient ACL check at [requests.rs:1070](/home/leo/zack-v2/crates/zack-core/src/requests.rs:1070) exposes its full question and card to the same recipient after the issue is made private.

Minimal fix. Intersect detail visibility with the current linked-issue ACL for each receiving connection. Use that result for the body, card, and outcome in list, inbox and wait, while preserving the restricted handoff invitation. [Architecture § Requests and handoffs](/home/leo/zack-v2/docs/ARCHITECTURE.md:133)

### Idempotency receipts recheck the first event instead of the full response

[sync.rs:351](/home/leo/zack-v2/crates/zack-core/src/sync.rs:351) saves subjects from only the first audit event and copies the full result at [sync.rs:366](/home/leo/zack-v2/crates/zack-core/src/sync.rs:366). [auth.rs:324](/home/leo/zack-v2/crates/zack-core/src/auth.rs:324) rechecks those subjects, then returns the saved DTO. A handoff answer can originally include a shared linked issue. After the issue owner makes it private, a new request read omits the issue at [requests.rs:542](/home/leo/zack-v2/crates/zack-core/src/requests.rs:542), while an authorized participant's retry still receives the saved issue ID. The fresh `key.request` path checks its linked issue at [lib.rs:297](/home/leo/zack-v2/crates/zack-core/src/lib.rs:297), but replay returns an unprojected current batch with that issue at [auth.rs:337](/home/leo/zack-v2/crates/zack-core/src/auth.rs:337).

Minimal fix. Store operation-specific result references and authorization dependencies. Revalidate each protected field or use the caller-aware projection on replay. Reject replays when the result itself is hidden. [API contract § Wire](/home/leo/zack-v2/docs/API_CONTRACT.md:9)

### Graph sync can expose private relations and their deletion

The delta upsert path at [sync.rs:936](/home/leo/zack-v2/crates/zack-core/src/sync.rs:936) checks endpoints and provenance but omits `memory_edges.scope` and `owner_id`. If a private edge's last private source or endpoint is later published, the edge itself stays private and `graph.get` still checks its stored scope at [graph.rs:18](/home/leo/zack-v2/crates/zack-memory/src/graph.rs:18). Core sync can nevertheless include it in a snapshot. On deletion, [sync.rs:513](/home/leo/zack-v2/crates/zack-core/src/sync.rs:513) sends an unconditionally workspace-wide tombstone, and [sync.rs:1162](/home/leo/zack-v2/crates/zack-core/src/sync.rs:1162) checks only that supplied audience. This exposes private relation IDs and deletions.

Minimal fix. Apply the stored edge scope and the source and endpoint checks in the shared edge projection. Save the original edge and dependency audience with the tombstone before removal. [Architecture § Commit, visibility and sync](/home/leo/zack-v2/docs/ARCHITECTURE.md:74)

### Issue completion omits the explicit agent authorization check

[issues.rs:1134](/home/leo/zack-v2/crates/zack-core/src/issues.rs:1134) passes the general edit predicate to the transition reducer. [issues.rs:73](/home/leo/zack-v2/crates/zack-core/src/issues.rs:73) allows editing based on assignment, authorship or a shared owner. The reducer checks proof and review status at [fsm/issue.rs:52](/home/leo/zack-v2/crates/zack-proto/src/fsm/issue.rs:52) without requiring an explicit completion grant. An agent with ordinary edit access can close non-review work, including work assigned to another agent of the same owner. [Architecture § Draft to task and suggestions](/home/leo/zack-v2/docs/ARCHITECTURE.md:111) limits agent closure to its own explicitly authorized work.

Minimal fix. Give the reducer a trusted completion permission derived from the caller's ownership or assignment and explicit grant. Gate agent finish on that permission in addition to proof and review.

### Snapshot continuation reads beyond its pinned commit, and delta DTOs do too

[sync.rs:1236](/home/leo/zack-v2/crates/zack-core/src/sync.rs:1236) preserves the first page's high-water value, but [sync.rs:1260](/home/leo/zack-v2/crates/zack-core/src/sync.rs:1260) fetches live rows from each continuation's transaction. An object inserted or updated after page one can appear in the completed snapshot at the older checkpoint. For deltas, [sync.rs:1307](/home/leo/zack-v2/crates/zack-core/src/sync.rs:1307) caps the log scan, but [sync.rs:1171](/home/leo/zack-v2/crates/zack-core/src/sync.rs:1171) materializes each upsert from the latest visible row. An older frame can include a later commit's revision, or omit its upsert after a later deletion. Clients can observe parts of a later multi-object operation while their cursor still precedes it.

Minimal fix. Materialize the authorized snapshot and high-water together, with a short TTL and continuation-time epoch check. Store commit-versioned delta payloads or equivalent revision references, then check current authorization when returning them. [Connector spec § Delta pagination](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:62)

### Addressed delivery cannot recover after a retention gap

[requests.rs:1921](/home/leo/zack-v2/crates/zack-core/src/requests.rs:1921) rejects all cursors below `retained_from`, including zero. The normal scan reads only `sync_log` at [sync.rs:1121](/home/leo/zack-v2/crates/zack-core/src/sync.rs:1121). Once retention advances past an offline session's durable acknowledgment, the prescribed zero-cursor recovery fails forever for that session. Starting from the retention floor alone cannot close the gap because [requests.rs:2025](/home/leo/zack-v2/crates/zack-core/src/requests.rs:2025) rejects a receipt whose start is ahead of the durable acknowledgment.

Minimal fix. For unfiltered zero-cursor waits on the caller's session, page the still-relevant authorized outcomes and open needs from durable request records in original sequence order. Sign the final recovery receipt against the session's durable start and current epoch. [Connector spec § Addressed delivery and local wake](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:74)

### The sweep does not run on the supported server path

[sweep.rs:38](/home/leo/zack-v2/crates/zack-core/src/sweep.rs:38) requires an unfiltered pool even to choose tenants. [access.rs:585](/home/leo/zack-v2/crates/zack-core/src/access.rs:585) returns `Unavailable` for the runtime role, which the integration test checks explicitly at [core_flows.rs:2005](/home/leo/zack-v2/crates/zack-core/tests/core_flows.rs:2005). The production executable closes its migration pool and starts serving without starting a sweep at [main.rs:81](/home/leo/zack-v2/crates/zack-server/src/main.rs:81). Expired one-use envelopes therefore retain their wrapped key and ciphertext until an out-of-band cleanup runs. In the receive path, any late erasure at [one_use.rs:175](/home/leo/zack-v2/crates/zack-vault/src/one_use.rs:175) rolls back with the error returned through [lib.rs:138](/home/leo/zack-v2/crates/zack-core/src/lib.rs:138).

Minimal fix. Wire startup and hourly sweeps into the worker lifecycle. Enumerate workspace IDs through a narrowly privileged maintenance path and run actual cleanup in tenant-scoped transactions. Keep the serving pool under forced RLS. [Architecture § Draft to task and suggestions](/home/leo/zack-v2/docs/ARCHITECTURE.md:111)

### Incremental v1 import silently leaves a rotated key on its old version

[migrate_v1.rs:1166](/home/leo/zack-v2/crates/zack-core/src/migrate_v1.rs:1166) computes `secrets.current_version` from the maximum source version but fingerprints the synthetic head row from only the bundle and name. The next import therefore counts the head as unchanged at [migrate_v1.rs:1359](/home/leo/zack-v2/crates/zack-core/src/migrate_v1.rs:1359) while inserting the new encrypted version. The report can mark the import applied even though v2 continues to advertise and use the previously current credential.

Minimal fix. Include the v1 head version in the synthetic fingerprint. Treat head movement as a conflict, or reconcile it transactionally after verifying the v2 head still matches the previously imported head. [Architecture § Migration and acceptance](/home/leo/zack-v2/docs/ARCHITECTURE.md:193)

## P2

### Sync cursors do not protect the pagination state

[access.rs:608](/home/leo/zack-v2/crates/zack-core/src/access.rs:608) derives a caller/query binding, and [access.rs:614](/home/leo/zack-v2/crates/zack-core/src/access.rs:614) accepts position fields from a separate unsigned payload. [sync.rs:1236](/home/leo/zack-v2/crates/zack-core/src/sync.rs:1236) trusts that payload for the scan position, start time and checkpoint. A modified continuation can therefore be accepted as complete with a partial snapshot or a changed high-water boundary instead of returning `CursorExpired`. Current row authorization is still evaluated.

Minimal fix. Issue opaque server-side snapshot handles and use authenticated delta cursors that bind the entire position to caller, epoch, query and expiry. Reject a delta continuation if its `since` is past the pinned high-water. [Connector spec § Delta pagination](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:62)

### Undo can remove a later replacement of an issue relation

[issues.rs:1234](/home/leo/zack-v2/crates/zack-core/src/issues.rs:1234) records the identity of the original edge. [issues.rs:1332](/home/leo/zack-v2/crates/zack-core/src/issues.rs:1332) ignores that identity and inverses the edge tuple using the issue's current revision. If a relation is deleted and then recreated between the same endpoints, undoing the original creation removes the replacement edge instead of reporting `StaleRevision`.

Minimal fix. Require the current edge to have the original recorded identity before undoing an insertion. Return `StaleRevision` when later changes replaced it. [Architecture § Commit, visibility and sync](/home/leo/zack-v2/docs/ARCHITECTURE.md:77)

### Undo can commit after its external notification was sent

[audit.rs:194](/home/leo/zack-v2/crates/zack-core/src/audit.rs:194) checks the static undoable flag and [audit.rs:252](/home/leo/zack-v2/crates/zack-core/src/audit.rs:252) cancels only pending outbox rows. An undoable issue transition with a sent notification can still be inverted. A claimed row also survives the inverse. The audit and issue can then show the reversal while recipients have already received, or may still receive, the original notification.

Minimal fix. Lock the event's outbox rows as part of the undo. Refuse once a row was sent or dispatch is uncertain. Cancel remaining unsent rows before applying the inverse. [Architecture § Commit, visibility and sync](/home/leo/zack-v2/docs/ARCHITECTURE.md:77)

### Receipt-free heartbeat retries can roll presence back

[lib.rs:142](/home/leo/zack-v2/crates/zack-core/src/lib.rs:142) treats an unchanged fresh heartbeat as quiet, and [lib.rs:148](/home/leo/zack-v2/crates/zack-core/src/lib.rs:148) records a receipt only for quiet acknowledgments. After the reply to a coalesced heartbeat is lost, a newer heartbeat can change presence. Retrying the older heartbeat with its original key then applies the older state as a fresh write via [auth.rs:195](/home/leo/zack-v2/crates/zack-core/src/auth.rs:195).

Minimal fix. Store a heartbeat receipt under the workspace lock, including for coalesced beats. Use an operation-specific receipt with no origin event for quiet writes. [API contract § Wire](/home/leo/zack-v2/docs/API_CONTRACT.md:9)

### An acknowledgment's retry can depend on someone else's event

[lib.rs:149](/home/leo/zack-v2/crates/zack-core/src/lib.rs:149) passes the workspace head to the regular receipt writer for a quiet `request.ack`. [sync.rs:351](/home/leo/zack-v2/crates/zack-core/src/sync.rs:351) attaches the first event at that head, even when it came from an unrelated write. If the head is a different user's private issue edit, the valid acknowledgment commits, but retrying it after a lost response fails with `NotFound` in [auth.rs:324](/home/leo/zack-v2/crates/zack-core/src/auth.rs:324).

Minimal fix. Store quiet acknowledgments without a domain event association. Bind their replay to the caller's current session and acknowledgment checkpoint. [Connector spec § Addressed delivery and local wake](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:75)

### New sessions inherit acknowledgments from other sessions

[auth.rs:198](/home/leo/zack-v2/crates/zack-core/src/auth.rs:198) initializes a new session's `acked_seq` from the highest acknowledgment on the installation. If two independent registrations share a profile, the second registration starts with work acknowledged on its behalf by the first, despite having no local durable completion for those events. Reusing the original session ID already preserves its checkpoint through the conflict-update path.

Minimal fix. Preserve acknowledgments for the same session ID. Initialize distinct sessions independently, or support an explicit authenticated transfer of the old session and its durable journal. [Connector spec § Delta pagination](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:51)

### Concurrent identical imports do not serialize the import-map check

[migrate_v1.rs:1347](/home/leo/zack-v2/crates/zack-core/src/migrate_v1.rs:1347) reads and compares `migration_map` before `apply` acquires the target workspace lock at [migrate_v1.rs:1422](/home/leo/zack-v2/crates/zack-core/src/migrate_v1.rs:1422). Two runs against the same source can both mark the same rows fresh. The second waits for the first to commit, then attempts duplicate inserts and errors despite identical source data.

Minimal fix. In apply mode, load and compare the map after locking the workspace in the target transaction. Keep the dry-run comparison read-only. [Architecture § Migration and acceptance](/home/leo/zack-v2/docs/ARCHITECTURE.md:193)

### Private saved-view existence changes the create response

[projects.rs:474](/home/leo/zack-v2/crates/zack-core/src/projects.rs:474) probes all saved-view IDs, while [projects.rs:483](/home/leo/zack-v2/crates/zack-core/src/projects.rs:483) normalizes a hidden row to `NotFound` only for positive expected revisions. With expected zero, a hidden saved-view ID is treated as a visible revision conflict. The same pattern occurs in the unfiltered issue and pending-draft ID probe at [issues.rs:947](/home/leo/zack-v2/crates/zack-core/src/issues.rs:947).

Minimal fix. Check visibility before disclosing a revision conflict. To make create responses independent of another owner's UUID, use a caller-scoped create identifier mapped to a server-generated record ID. [API contract § Errors](/home/leo/zack-v2/docs/API_CONTRACT.md:221)

VERDICT: REQUEST_CHANGES
