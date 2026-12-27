# Zack CLI security and correctness findings

## P1

### Profile storage can lose its lock and directory identity

[profile.rs:109](/home/leo/zack-v2/crates/zack-cli/src/profile.rs:109), [profile.rs:223](/home/leo/zack-v2/crates/zack-cli/src/profile.rs:223), [profile.rs:273](/home/leo/zack-v2/crates/zack-cli/src/profile.rs:273), [profile.rs:349](/home/leo/zack-v2/crates/zack-cli/src/profile.rs:349)

The private-directory checks inspect the last component, and the lock, temp creation, rename and directory sync resolve paths again. With a profile store below a replaceable ancestor, processes can acquire different lock inodes for the same profile name and both carry out refresh or persistence. The mode repair can also follow a directory substitution between its metadata check and chmod. Open and validate each relevant directory beneath a trusted ancestor, require the effective user's ownership, and perform no-follow opens, chmod, rename and sync through those directory or file handles. Validate that the stable lock handle is a regular owner-only file.

### A lost refresh reply can turn a temporary outage into revocation

[client.rs:134](/home/leo/zack-v2/crates/zack-cli/src/client.rs:134), [client.rs:257](/home/leo/zack-v2/crates/zack-cli/src/client.rs:257), [oauth.rs:656](/home/leo/zack-v2/crates/zack-server/src/oauth.rs:656), [oauth.rs:690](/home/leo/zack-v2/crates/zack-server/src/oauth.rs:690)

Four requests with individual 15-second timeouts share a fixed refresh generation and have no common deadline. If the first request rotates successfully and the first two replies time out, the third request starts after the 30-second successor grace period. The server can revoke the family for presenting the old generation, and the CLI clears its credentials. Use a single monotonic deadline anchored at the first attempt, budget each retry and sleep within it, and require reconnection when the outcome remains unknown past that deadline.

### Reconnecting reuses delivery state from a different installation

[connect.rs:209](/home/leo/zack-v2/crates/zack-cli/src/connect.rs:209), [connect.rs:233](/home/leo/zack-v2/crates/zack-cli/src/connect.rs:233), [daemon.rs:169](/home/leo/zack-v2/crates/zack-cli/src/daemon.rs:169), [daemon.rs:397](/home/leo/zack-v2/crates/zack-cli/src/daemon.rs:397), [auth.rs:199](/home/leo/zack-v2/crates/zack-core/src/auth.rs:199)

A fresh device grant replaces the connection and proof key under an existing profile ID based on origin, workspace and actor alone. After reconnect, the daemon loads the previous installation's sessions and journal. The new connection's server cursor can start at zero while the local `confirmed` value is positive. Delivery skips eligible signals through that old value and acknowledges them on the new connection. Allocate a distinct profile and delivery state for each installation, switch managed launch configuration explicitly, and pin open clients to their original connection during reload and refresh.

### Vault environment names can redirect a child to executable configuration

[keys.rs:28](/home/leo/zack-v2/crates/zack-cli/src/keys.rs:28), [keys.rs:317](/home/leo/zack-v2/crates/zack-cli/src/keys.rs:317), [lib.rs:300](/home/leo/zack-v2/crates/zack-cli/src/lib.rs:300)

`GIT_CONFIG_GLOBAL` passes the uppercase grammar and denylist in both run and one-use receive. Its value selects the invoking Git process's global config file. A verifier that uses Git can therefore load a different configuration, including a different helper, based on a redeemed value. Extend the fixed runtime policy to cover Git's configuration override names and prefixes, and validate it in the shared child launch path as well as before redemption.

### A hook can acknowledge a page without receiving its notification

[daemon.rs:365](/home/leo/zack-v2/crates/zack-cli/src/daemon.rs:365), [daemon.rs:413](/home/leo/zack-v2/crates/zack-cli/src/daemon.rs:413), [daemon.rs:563](/home/leo/zack-v2/crates/zack-cli/src/daemon.rs:563)

A hook wrapper can close its input and exit zero. The daemon discards the resulting pipe write error, records the effect, and acknowledges the page. That range will be skipped on restart even though the hook received no notification. Propagate stdin write failures and include the write in the hook deadline. Require the registered adapter to return success after durable acceptance.

### Offload cleanup can delete files outside the profile

[mcp_stdio.rs:274](/home/leo/zack-v2/crates/zack-cli/src/mcp_stdio.rs:274), [mcp_stdio.rs:482](/home/leo/zack-v2/crates/zack-cli/src/mcp_stdio.rs:482), [client.rs:276](/home/leo/zack-v2/crates/zack-cli/src/client.rs:276)

Cleanup enumerates the offload path before validating it and unlinks every sufficiently old entry. A profile restored with a symlink at `offloads` is traversed on the first MCP call. Refresh revocation sets the age threshold to zero and attempts to unlink every entry in the target directory. Open and validate the owner-only offload directory without following symlinks before cleanup, and unlink only generated result files relative to the verified handle.

### Stdio batch apply can commit a prefix and return an error

[mcp_stdio.rs:243](/home/leo/zack-v2/crates/zack-cli/src/mcp_stdio.rs:243), [mcp.rs:843](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:843), [mcp.rs:864](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:864), [cli_flows.rs:1280](/home/leo/zack-v2/crates/zack-cli/tests/cli_flows.rs:1280)

Stdio delegates every multi-write batch to HTTP `apply` for atomicity. The current server executes each write in a separate dispatch and explicitly returns an already-applied prefix when a later item fails. A valid first edit followed by a stale revision produces a partial commit despite the transaction guarantee in the API contract. Route stdio through a server batch implementation that validates and commits all items in one transaction. Add a real client/server regression for a failure in the second item.

### Large batch apply returns an offload that has already been deleted

[mcp_stdio.rs:247](/home/leo/zack-v2/crates/zack-cli/src/mcp_stdio.rs:247), [client.rs:610](/home/leo/zack-v2/crates/zack-cli/src/client.rs:610), [mcp.rs:123](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:123), [mcp.rs:485](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:485)

A successful batch whose result crosses the HTTP inline budget returns a `zack://results/…` resource. The bridge deletes the temporary HTTP session before stdio sees the response. The server deletes the resource with that session, and stdio forwards the compact object with the expired URI. The mutation may have succeeded while the caller has only its preview. Read the bounded resource under the original authenticated session, store the complete result as an owner-only local offload, and then end the session.

## P2

### Sign-in displays a verification link outside the pinned origin

[connect.rs:134](/home/leo/zack-v2/crates/zack-cli/src/connect.rs:134), [connect.rs:155](/home/leo/zack-v2/crates/zack-cli/src/connect.rs:155)

An HTTPS device endpoint can return a different host or a non-loopback HTTP verification URL, which the CLI prints as the sign-in destination. The browser sign-in therefore has different origin guarantees than the device exchange. Compare the parsed link origin against the pinned origin, require the expected `/connect/:code` route, and reject URL userinfo.

### OAuth errors copy credential-bearing text into diagnostics

[client.rs:41](/home/leo/zack-v2/crates/zack-cli/src/client.rs:41), [client.rs:153](/home/leo/zack-v2/crates/zack-cli/src/client.rs:153), [client.rs:287](/home/leo/zack-v2/crates/zack-cli/src/client.rs:287), [connect.rs:184](/home/leo/zack-v2/crates/zack-cli/src/connect.rs:184)

If a user supplies a URL with userinfo, validation rejects it but embeds the original URL in the terminal error. OAuth diagnostics also print remote error prose verbatim, so an intermediary that echoes a submitted form field can put a verifier or token in stderr. Use diagnostics free of original URL userinfo and map OAuth status and known error codes to local messages.

### A custom Zack wrapper is mistaken for a managed config entry

[adapters.rs:128](/home/leo/zack-v2/crates/zack-cli/src/adapters.rs:128), [adapters.rs:164](/home/leo/zack-v2/crates/zack-cli/src/adapters.rs:164), [adapters.rs:191](/home/leo/zack-v2/crates/zack-cli/src/adapters.rs:191)

A manually installed wrapper named `zack` launched with the standard MCP arguments passes the ownership heuristic. Reconnecting replaces its executable or profile in all five adapters. Persist a per-target ownership record with the exact command and args that Zack previously installed, and report a collision when the current entry differs from that record.

### Updating argv removes user comments inside the array

[adapters.rs:177](/home/leo/zack-v2/crates/zack-cli/src/adapters.rs:177), [jsonc.rs:215](/home/leo/zack-v2/crates/zack-cli/src/jsonc.rs:215), [toml_section.rs:297](/home/leo/zack-v2/crates/zack-cli/src/toml_section.rs:297)

A managed Codex or OpenCode config can have comments beside individual argv elements. Switching the MCP surface reserializes the complete array span and strips those comments. Use comment-preserving array element edits for managed argv in TOML and JSONC.

### Daemon readiness trusts the socket server without authenticating it

[daemon.rs:458](/home/leo/zack-v2/crates/zack-cli/src/daemon.rs:458), [daemon.rs:580](/home/leo/zack-v2/crates/zack-cli/src/daemon.rs:580), [daemon.rs:597](/home/leo/zack-v2/crates/zack-cli/src/daemon.rs:597), [daemon.rs:612](/home/leo/zack-v2/crates/zack-cli/src/daemon.rs:612)

The daemon checks inbound peer credentials. The status client accepts any parsed JSON from the socket. With a custom socket path in a shared directory, a listener owned by another user can occupy the path and cause the CLI to return success without starting Zack. Verify the connected peer's UID and require a successful status reply for the expected profile before declaring readiness.

### Stdio offloads can outlive their TTL or be written under a new default profile

[mcp_stdio.rs:51](/home/leo/zack-v2/crates/zack-cli/src/mcp_stdio.rs:51), [mcp_stdio.rs:274](/home/leo/zack-v2/crates/zack-cli/src/mcp_stdio.rs:274), [mcp_stdio.rs:482](/home/leo/zack-v2/crates/zack-cli/src/mcp_stdio.rs:482)

An implicit-profile MCP process caches the first API client, then resolves the current default again when writing a result. Changing the default while it runs can store the first profile's result in the second profile's directory. Separately, small requests on a long-lived process never run cleanup, and an idle offload remains readable beyond 15 minutes. Bind offloads to the client that generated them, expire them on a timer, and invalidate them when that connection loses access.

### Private HTTP bodies and replaced token strings are freed without clearing

[client.rs:81](/home/leo/zack-v2/crates/zack-cli/src/client.rs:81), [client.rs:135](/home/leo/zack-v2/crates/zack-cli/src/client.rs:135), [client.rs:296](/home/leo/zack-v2/crates/zack-cli/src/client.rs:296), [client.rs:421](/home/leo/zack-v2/crates/zack-cli/src/client.rs:421), [keys.rs:202](/home/leo/zack-v2/crates/zack-cli/src/keys.rs:202)

The sensitive caller buffers have zeroizing owners, but the transport copies them to plain vectors, and form encoding also retains a plain URL query allocation. A key set or refresh can finish while the released allocations still contain key or token bytes. Replacing the disk token fields likewise drops the old strings before `Profile::drop` can clear them. Serialize forms directly into clearable storage, keep an owned zeroizing body through transport handoff where the API allows it, and clear tokens before replacing them.

VERDICT: REQUEST_CHANGES
