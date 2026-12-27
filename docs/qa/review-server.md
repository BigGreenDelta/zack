# Zack server security and correctness review

## P1

### A legacy human token can authorize an agent's own key request

[auth.rs](/home/leo/zack-v2/crates/zack-server/src/auth.rs:78) maps a v1 token to its stored actor and bypasses bearer scope checks for that credential type. [The v1 lookup](/home/leo/zack-v2/crates/zack-server/src/auth.rs:302) retains the human identity of a human-owned token. [API dispatch](/home/leo/zack-v2/crates/zack-server/src/api.rs:142) forwards that identity to [key grant](/home/leo/zack-v2/crates/zack-vault/src/leases.rs:476), which checks the actor kind and collection approver membership. An agent process holding the legacy token of an eligible approver can therefore authorize a pending lease addressed to its own separately bound installation without a human decision.

**Fix.** Carry credential assurance through the common decision dispatch. Exclude legacy tokens and unproved bearers from human-only decisions. Require a browser session or a proven first-party human installation and retain the operation's recipient and revision checks. [API contract](/home/leo/zack-v2/docs/API_CONTRACT.md:16)

### The HTTP listener does not enforce the configured HTTPS boundary

[main.rs](/home/leo/zack-v2/crates/zack-server/src/main.rs:62) checks the string in `ZACK_PUBLIC_ORIGIN`, then [binds plain HTTP on every interface](/home/leo/zack-v2/crates/zack-server/src/main.rs:108). [REST dispatch](/home/leo/zack-v2/crates/zack-server/src/api.rs:323) accepts private operations without checking the actual transport. Whenever the backend listener is reachable directly, a request to it can carry a private key value or receive a redeemed value over cleartext. Loopback development configuration also listens on non-loopback interfaces.

**Fix.** Bind HTTP development mode to loopback. In production terminate TLS at the server or restrict backend HTTP to a trusted TLS ingress and enforce that boundary before accepting credentials or reading private request bodies. [Connector contract](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:23) · [OWASP transport guidance](https://cheatsheetseries.owasp.org/cheatsheets/Authentication_Cheat_Sheet.html#transmit-passwords-only-over-tls-or-other-strong-transport)

### Code Mode apply commits a prefix of a failed batch

[mcp.rs](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:843) commits the outer reservation separately, then sends each item through [the single-operation commit path](/home/leo/zack-v2/crates/zack-core/src/lib.rs:121). A valid first update followed by an update with a stale revision returns an error while the first update and its receipt remain committed. Runtime-generated proposals can also enter a multi-item batch because the syntactic [single-item check](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:782) misses writes that the domain stages based on actor policy.

**Fix.** Execute and authorize the full batch in one workspace transaction. Keep the reservation, effects and receipts in that transaction. Roll back on any failing member or a review outcome in a multi-item batch. Publish hints after commit. [API contract](/home/leo/zack-v2/docs/API_CONTRACT.md:241)

### Offloaded page contents remain accessible after the page is withdrawn

[mcp.rs](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:485) stores the full result with actor, connection, epoch and optional MCP session. [Resource reads](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:606) only match those values. If an authorized user gets an offload for a large workspace page and its creation is then undone, a fresh read excludes the archived page, but the old resource still serves its contents until expiry. [Archiving](/home/leo/zack-v2/crates/zack-core/src/audit.rs:127) writes the tombstone without changing the epoch, and [the page undo path](/home/leo/zack-v2/crates/zack-core/src/audit.rs:282) uses that helper.

**Fix.** Record the source references and access conditions for each offload. Reuse the current read authorization checks for those sources before serving a chunk. [Connector contract](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:98)

### Server startup ignores the previous deployment key

[main.rs](/home/leo/zack-v2/crates/zack-server/src/main.rs:15) reads only `ZACK_REQUEST_SECRET_KEY` and always constructs an epoch-1 root. [The transport key ring](/home/leo/zack-v2/crates/zack-server/src/keys.rs:62) only receives previous keys that are present on the root. Restarting with a new current key and the documented previous key therefore rejects existing sessions and refresh tokens and cannot open previously sealed successors.

**Fix.** Validate both settings at startup and construct the root with its configured epochs and previous key. Keep the active epoch stable when retiring the fallback. Preserve short-lived proof replay records across rotation as well. [Deployment requirement](/home/leo/zack-v2/docs/DEPLOY.md:13) · [Vault root loader](/home/leo/zack-v2/crates/zack-vault/src/lib.rs:25) · [Proof replay digest](/home/leo/zack-v2/crates/zack-server/src/auth.rs:406)

### Reconnect and family revocation lock the same rows in opposite order

Device redemption takes the workspace lock before [revoking a replaced installation's family](/home/leo/zack-v2/crates/zack-server/src/oauth.rs:436). Explicit revocation or refresh reuse takes [the family row lock](/home/leo/zack-v2/crates/zack-server/src/oauth.rs:579) before [requesting the workspace lock](/home/leo/zack-v2/crates/zack-server/src/oauth.rs:697). If a reconnect races with revocation of that same installation, each transaction can hold the lock the other needs. PostgreSQL aborts one and the losing request fails.

**Fix.** Use workspace-then-family lock ordering for every path that needs both. Read the revocation state and grace deadline after taking the locks.

### An HTML approval can commit content the reviewer cannot see

[html.rs](/home/leo/zack-v2/crates/zack-server/src/html.rs:900) builds proposal changes from the frozen input with empty before-values. [The renderer](/home/leo/zack-v2/crates/zack-server/src/html.rs:1006) clips each proposed value at 600 characters and [still renders Approve](/home/leo/zack-v2/crates/zack-server/src/html.rs:1100). A reviewer can approve a long page proposal while seeing only its harmless opening. [Proposal resolution](/home/leo/zack-v2/crates/zack-core/src/issues.rs:1695) applies all of its frozen Markdown.

**Fix.** Allow approval only after the reviewer can inspect every changed field and its current value against the bound revision. Use a full authenticated review view for changes that exceed the companion page budget. [API contract](/home/leo/zack-v2/docs/API_CONTRACT.md:242)

## P2

### Open legacy-token streams survive token revocation

[The initial v1 lookup](/home/leo/zack-v2/crates/zack-server/src/auth.rs:302) rejects revoked tokens and applies the idle cutoff. [Stream revalidation](/home/leo/zack-v2/crates/zack-server/src/auth.rs:156) checks only the synthesized connection for a legacy token, which has no family or expiry. Revoking the token row alone rejects new requests while an already-open SSE or WebSocket continues receiving workspace hints. [Both transports use this check](/home/leo/zack-v2/crates/zack-server/src/stream.rs:86).

**Fix.** Revalidate the legacy token row by workspace and credential ID, including revocation and idle expiry. Close both transports when that check fails.

### MCP sessions accept a different protocol version after initialization

[The session binding](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:63) stores the principal, origin and surface but omits protocol version. [Subsequent requests](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:164) accept any supported version. A session initialized with `2024-11-05` also accepts an explicit `2025-03-26` header.

**Fix.** Store the negotiated version in the session and reject contradictory protocol headers on later calls. [Connector contract](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:96)

### OTP verification can finish after the challenge deadline

[auth.rs](/home/leo/zack-v2/crates/zack-server/src/auth.rs:700) checks expiry when charging the attempt and commits that transaction. [The second transaction](/home/leo/zack-v2/crates/zack-server/src/auth.rs:731) consumes the challenge based on pending state alone. A correct verification that waits for a database connection across the deadline still opens a session.

**Fix.** Require `expires_at > clock_timestamp()` on the atomic consume statement immediately before session creation. Keep the committed five-attempt accounting. [Connector contract](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:32)

### Proxy-mode IP limits disappear when forwarding metadata is missing

[auth.rs](/home/leo/zack-v2/crates/zack-server/src/auth.rs:498) accepts the final `X-Forwarded-For` value as a raw string in proxy mode. The shared throttle allows the request when that header is absent. On a proxy path that omits it, the email and verification endpoints lose their per-IP limit. The per-address issuance and per-challenge attempt caps still apply.

**Fix.** Only use forwarding data from a trusted immediate peer. Parse a canonical IP address and fall back to the socket peer or reject the request when the trusted forwarding information is unavailable. [Connector contract](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:32)

### Device initiation can issue a code the same server cannot open

[oauth.rs](/home/leo/zack-v2/crates/zack-server/src/oauth.rs:159) can create a device grant in an explicit workspace other than the configured home. [The browser lookup](/home/leo/zack-v2/crates/zack-server/src/html.rs:355) and [token poll](/home/leo/zack-v2/crates/zack-server/src/oauth.rs:315) both use [the home workspace scope](/home/leo/zack-v2/crates/zack-server/src/lib.rs:108). With enforced tenant filtering and two workspaces, initiation returns a code and URL for the other workspace, then the browser and poll cannot find the challenge. [Tenant policy](/home/leo/zack-v2/migrations/0002_rls.sql:71)

**Fix.** On a workspace-pinned server, reject a foreign workspace during initiation. For deployments that support both workspaces, use a narrowly scoped challenge routing lookup and keep approval and redemption tenant-bound.

### A delayed GitHub close can overwrite a newer reopen

[webhooks.rs](/home/leo/zack-v2/crates/zack-server/src/webhooks.rs:268) only advances `provider_updated_at` when the visible PR tuple changes. If a reopen arrives first with the same open state, URL and head SHA already stored, the watermark stays old. A delayed close with a timestamp between the stored watermark and the reopen then changes the link to closed. The handler never rereads the provider state.

**Fix.** Persist the newest provider revision even when display fields are identical. Reconcile reordered or ambiguous deliveries against the current PR state. [Connector contract](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:104)

### Configured GitHub transitions are never applied

[webhooks.rs](/home/leo/zack-v2/crates/zack-server/src/webhooks.rs:222) leaves deliveries pending when a changed PR link has an applicable `on_open` or `on_merge` setting. [Server startup](/home/leo/zack-v2/crates/zack-server/src/main.rs:98) starts no delivery consumer and the webhook handler returns success. A repository with a configured merge transition updates the PR link while the issue status stays unchanged, with no skipped-transition record.

**Fix.** Process those durable deliveries through the issue reducer, then record completion or the reason the transition was skipped. [Connector contract](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:104)

### Slack OAuth returns success without installing the connector

[webhooks.rs](/home/leo/zack-v2/crates/zack-server/src/webhooks.rs:452) validates and consumes the OAuth state but treats the presence of a code as success. The callback never exchanges the code, verifies the team or persists an installation. An admin can finish Slack consent and receive a 200 response while Zack remains disconnected.

**Fix.** Exchange the code server-side, verify the workspace and account binding, and persist the installation and credential handle before returning success. Recheck that the callback session is still an authorized admin. [Connector contract](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:18)

### Health reports ready based on connectivity alone

[health.rs](/home/leo/zack-v2/crates/zack-server/src/health.rs:8) returns 200 whenever `SELECT 1` works. The standalone process runs migrations at startup, but the health handler reports ready even when the runtime role can connect without the required schema grants or when the delivery worker is unavailable. The regular endpoints then fail or deliveries stay pending.

**Fix.** Verify required schema and runtime access and include worker readiness in the same bounded probe. Return 503 with the existing safe response shape when a required dependency is unavailable. [Connector contract](/home/leo/zack-v2/docs/CONNECTOR_SPEC.md:20)

VERDICT: REQUEST_CHANGES
