# Browser setup and coding agent handoff

Two external agents can already coordinate through Zack without an embedded model. People handle sign-in and required decisions. The agents exchange status, evidence and a key reference directly.

## Working path at `1690d85d`

Example with a test mail domain. Give each agent its own identity and installation. The existing [handoff policy](requests.md) decides whether a person needs to release a job. Using a stored key is a separate decision.

1. **Coding agent** checks `key.list`. For a missing key, file one [`request.handoff`](../packages/core/src/ops/requests.ts) on the task with `form: "text"`, browser capability or target, domain, reason, success criteria, deadline and a stable `idempotencyKey`. `key.request` requires a known name.
2. **Browser agent** checks `prime`, claims an unassigned need and waits for release if required. Send “DNS pending” with `request.answer`. Use `request.takeover` for sign-in. Store a new key in the owner’s existing collection through private stdin with [`zack keys set mail/MAIL_API_KEY`](../packages/cli/src/keys.ts). Use `request.deliver` with evidence and “Verified mail.example.test. Reference mail/MAIL_API_KEY”.
3. **Coding agent** checks the reference with `key.get`, requests access from the destination CLI profile and waits on the [`key.request` batch ID](../packages/core/src/ops/key-reviews.ts). After approval run `zack keys run mail/MAIL_API_KEY -- ./verify` and record proof.

The [registry](../packages/core/src/ops/index.ts) serves CLI, REST `POST /api/v1/op/<name>` and MCP. Grouped MCP exposes `zack_request` and `zack_key`. [Code Mode](../apps/web/src/server/code.server.ts) uses `execute` for reads and `apply` for writes. Keep values in private CLI or REST calls.

[Addressed signals](../packages/core/src/agent-signals.ts) cover handoffs, replies, outcomes and requested keys. Use [`zack wait --since last`](../packages/cli/src/wait.ts) or persist the cursor from `request.wait({since, seconds: 8})`. A [runner](runner.md#interactive-sessions) can resume a registered session. Other clients must listen or read `prime` on restart. Web Push reaches people. `zack watch` streams live changes. Neither starts an idle MCP client.

## Priorities from local tests

1. **Bound waits (implemented here).** The default 12-second wait could outlast the [10-second Code Mode limit](../packages/core/src/code/contract.ts). The [poll](../packages/core/src/ops/wait.ts) now leaves one second of the remaining budget for the reply and respects cancellation. On an empty page, resume with the returned cursor. This is an in-place server update with no schema or client changes.
2. **Prevent duplicate approvals.** Two identical direct `key.request` calls created two cards. Support an optional retry key scoped to caller and installation. Return the original batch’s current status. Reject changed input. Code Mode already supports batch retries.
3. **Verify references.** A text result carries a name as prose. A credential handoff signals storage but requires the value again to close. Allow optional `keyRef` on text deliveries. Verify a stored version and both parties’ visibility. Recheck access on `request.wait`. Reuse the outcome signal and preserve [one-use credentials](../packages/core/src/ops/request-secrets.ts). A reference grants no access.
4. **Resume on another machine.** Use the existing runner for registered sessions. For external clients, document a small adapter that resumes `request.wait` from its last processed cursor, deduplicates events, acknowledges only after processing and checks `prime` on restart. If a host cannot run a listener, show that it will resume on the next session. Keep all model calls in the external client.

Ship changes as optional inputs and results on the existing operations. Older clients can continue using text deliveries. No second queue or embedded model is needed.

## Acceptance test

Extend the [Stripe test](../packages/core/test/stripe-handoff.e2e.test.ts) with the new-key flow, reconnect, one approval, wrong-installation denial and a check for leaked values in history and signals. Local tests simulated provider evidence. Live DNS, browser login and remote wake remain unverified.
