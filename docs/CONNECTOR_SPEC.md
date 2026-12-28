# Zack v2 connector specification

All adapters share [the operation registry](API_CONTRACT.md) and [the same state machines](ARCHITECTURE.md). Transport endpoints handle authentication, protocol negotiation, replication, assets and signed provider messages. They add no alternate domain commands. Treat all inbound text and webhook content as untrusted data.

## Axum surface

| Method and path | Contract |
|---|---|
| POST `/api/v1/op/{name}` | One typed operation. Private variants use first-party bound CLI credentials, TLS, no-store, body logging disabled and no redirects. |
| GET `/api/v1/ops` | `ops` discovery with name, kind and pagination. Report per-channel schemas. |
| GET `/api/v1/sync?since=<seq>` | Authorized snapshot or ordered deltas. Optional limit, cursor and epoch. |
| GET `/api/v1/stream` | Accept text/event-stream or WebSocket upgrade. Same hints and cursor semantics. |
| POST, GET, DELETE `/mcp`, `/mcp/code` | Streamable HTTP JSON-RPC, protocol negotiation, initialize, tools/list, tools/call, resources/read, cancellation, optional event stream and session termination. |
| POST `/api/auth/email`, `/api/auth/verify` | Rate-limited email OTP or single-use magic-link exchange. |
| POST `/oauth/device/code`, `/oauth/token`, `/oauth/revoke` | Device initiation, poll or refresh grants, revoke family. |
| GET `/connect` | The same page for a person who types the code by hand. |
| GET, POST `/connect/:code`, `/approve/:id` | Server-rendered sign-in and device consent or typed decision. GET only displays. POST checks origin, CSRF, actor, nonce, revision and expiry. |
| GET `/download`, `/setup.md`, `/install.sh` | Platform release links, concise instructions, and a shell installer for the signed app and CLI that also updates, signs in and uninstalls. |
| GET `/api/slack/install`, `/api/slack/callback` | Admin-bound OAuth state and verified installation. |
| POST `/api/slack/events`, `/api/slack/actions`, `/api/github/webhook` | Authenticated provider delivery, deduplication and acknowledgment. |
| GET `/api/health` | 200 ready or 503 unavailable after DB, migrations and worker checks. No sensitive diagnostics. |
| GET `/app/*` | Optional versioned static Rune-WASM artifacts, isolated from API paths. |

Require HTTPS outside loopback, trusted configured public origin, explicit allowed browser origins, secure HttpOnly SameSite session cookies, no embedded third-party scripts, no-referrer and no-store for sensitive pages. Suppress URL tokens in access logs. Render each tiny public route with Rust, under 50,000 uncompressed bytes including inline styles. No JavaScript dependency. Forms must work on phone and desktop with keyboard, clear human-readable consequences and actionable stale-state recovery. A code, link preview, redirect or provider notification alone authorizes no change. Release downloads are platform-selected, versioned and verified against a signed manifest with a pinned release key before install.

## Installation and rotation

```sh
zack connect      # sign in, set up every agent client, repair
zack doctor       # repair without ever asking for a sign-in
zack disconnect   # end the sign-ins of this computer and take back what Zack put here, and nothing else
```

`--url` defaults to the server of the current profile, else to the server that `install.sh` came from (the file `server` in the Zack root), else to `ZACK_DEFAULT_ORIGIN` of the release build. The public release and a build from source have none and ask for the address, as the app does on its first screen. `--switch` signs in as somebody else. Every command refuses a Zack root below a folder that other accounts can write to. `connect` and `doctor` take that right away, and say so, when the folder is the user's own below the home and nobody else is in its group (a umask of 002 leaves `~/.config` like that). A home folder like that is accepted as it is. `--json` prints one event per line (`waiting`, `signed_in`, `switched`, `client`, `problem`, `done`) for the desktop app. When the agents already have a sign-in, `waiting` names the person behind them, and the app answers on stdin with `{"person":"<id>"}` of the one who signed in. The same person keeps everything. For another one the approval of the app also gives the agents a new sign-in, the old one is revoked, and the app says so. An error ends the output with a `problem` and without `done`. The app then says that the agents may still belong to somebody else, and keeps that and every `problem` in sight, also after a restart, until a later sign-in settles it.

**One approval, two sign-ins.** The person's sign-in and the agents' sign-in stay separate connections, because only a person may decide. A `zack-app` device request can name the agents' request with `with=<device_code>`. The server answers `"linked": true`, shows both on one page and decides both in one transaction. The app stores its own sign-in in `app/profile.json` below the Zack root, mode 0600, and renews it itself. It never opens a profile of an agent. At a local screen with the app installed `zack connect` asks for both the same way.

1. Normalize and pin the trusted origin. Reuse an eligible profile. Otherwise generate an installation proof key and PKCE verifier locally, protect both under the OS account, and submit the client ID, display label, public key and S256 challenge. The device reply has device_code, user_code, verification_uri_complete, interval and expires_in. Print the clickable `/connect/:code` URL immediately, and open it in the browser when a person sits at a local terminal. Keep device_code and verifier private. Start polling automatically.
2. The browser shows the requesting installation, agent, workspace and scopes. Authenticate by single-use OTP or magic link. Bind challenges to purpose, identity, code and expiry. Limit guesses and issuance per identity and IP, return uniform issuance responses, consume on verified POST and expire in ten minutes. In explicit loopback development mode only, show the OTP on the dedicated local development console. Production logs exclude OTP, link, verifier, cookies and tokens.
3. Poll at the issued interval. On authorization_pending continue. On slow_down add five seconds to the interval. Use capped exponential backoff with jitter on network errors and honor Retry-After. Stop on denial, cancellation or expiry and print the reconnect command. The device grant must verify PKCE, client and installation proof. No typing a completion word or copying a token.
4. Sign bound requests with the installation key over method, canonical target, body digest, token binding, timestamp and fresh nonce. Reject replay and time skew beyond 60 s. Store short-lived replay digests in auth_challenges. Require proof on device redemption, refresh and private vault access. Use a distinct proof key for every installation. Use one profile per origin, workspace, actor and installation. Private directory mode 0700, credential file 0600 or corresponding OS ACL. Reject symlinks. Write temporary sibling, fsync, atomic rename, fsync directory. Use a separate stable lock file shared by daemon, CLI and stdio processes.
5. For refresh share one in-process future and one interprocess lock. Re-read generation under lock. If another process already installed a usable successor, use it. Otherwise refresh once, atomically persist and release. A lost response retries the same generation with fresh proof during the 30 s grace window. The server returns the same sealed successor. After a second auth failure stop, report reconnect once and suspend reconnection loops. Revocation clears credentials and the corresponding profile only.
6. Install the exact base skill from [API contract](API_CONTRACT.md#installed-base-skillmd). Merge only the managed `zack` entry in each detected client, preserving unowned values and comments. Use the absolute CLI path, argv `["mcp","--profile",profile_id]` and no token in config. Prefer stdio with the local profile. `--code` selects the two-tool surface. Validate, keep a copy of the file from before the first change in `config-backup` in the Zack root, replace atomically and verify with a fresh initialize/tools/list. Detect unmanaged collisions and report the exact entry left unchanged. No interactive overwrite. Entries of version 1 are recognized by their exact shape, `node …/zack` with `mcp`, `hook`, `__zack-request-hook` or `__zack-idle-claude`. The server entry is replaced in place. Hooks, the marked block in instruction files and skills that still match the ledger of version 1 are removed. An edited skill stays and is named. The background runner of version 1 (`zack-runner-<profile>.service`, `com.zack.runner.<profile>.plist`) is stopped and removed. Its file and the caches `ops-*.json` and `version-*` move to `v1-backup` in the Zack root, mode 0700, which nothing here ever deletes.
   `zack disconnect` takes away only what it can prove Zack put there. A file that still is the one Zack wrote (by its digest) goes back byte for byte. In any other file the entry goes by its structure and the lines around it stay. Before it is written, a full parser reads the whole file: everything but the entry has to be equal, or the file stays as it is. Fields that the person added to the entry go with it and are named. An entry whose command or arguments were changed stays. A copy in `config-backup` goes once its file has the same bytes again, every other one stays and is named. When an entry, a skill or the listener stays, the exit status is not 0, and `install.sh --uninstall` keeps the command for a second try.
7. Install and start one user-scoped `zack daemon` per profile via systemd user, launchd or the Windows user task service. Verify readiness through authenticated local IPC. On unsupported hosts start a foreground listener when requested and disclose next-session recovery. Print the connected identity and one line per client. Name the listener only when it does not run. When the output is not a terminal, end with the first compact briefing. Reconnecting repairs missing managed entries without rotating a healthy profile. On a Mac this is a launch agent in `~/Library/LaunchAgents`, which starts at sign-in and after a crash. Over SSH, without a session at the screen, the listener runs until sign-out and the agent takes over at the next sign-in. `zack disconnect` removes it.

| Client | Adapter target and fields |
|---|---|
| Claude Code | User-scope MCP config, `mcpServers.zack` with command and args. Use the native user config path or its supported config adapter. |
| Codex | `$CODEX_HOME/config.toml` or `~/.codex/config.toml`, `mcp_servers.zack` with command and args |
| Cursor | `~/.cursor/mcp.json`, `mcpServers.zack` with command and args |
| Antigravity | Active user profile MCP config, including `~/.gemini/antigravity/mcp_config.json` where present, `mcpServers.zack` |
| Gemini CLI | `~/.gemini/settings.json` where present, `mcpServers.zack` |
| Hermes | `~/.hermes/config.yaml`, `mcp_servers.zack` as a plain block. Any other form is left alone and named. |
| OpenCode | Active XDG `opencode/opencode.json[c]`, `mcp.zack` with type local, enabled true and command argv array |

**Session start.** The stdio server answers `initialize` with one fixed `instructions` text, because clients keep the first one they saw. It holds no counts and asks the server nothing. Claude Code, Codex and OpenCode sessions that nobody else hosts read that Zack wakes them, every other client that the answer waits in `prime`. Live state is in `prime` with `lines:true`: answered requests first, then own work, then free work, at most eight lines.

Resolve client-specific config overrides and supported skill roots before editing. Install `zack/SKILL.md` once per distinct supported root. Unsupported skill hosts retain MCP discovery. Use Rust JSONC and TOML editing with round-trip tests. No package manager, JavaScript runtime or project-file edits. Surface each unsupported platform or incompatible format explicitly. Help and invalid flags are side-effect free. `zack --help` opens with the connect command.

## Delta pagination

`Seq` is the workspace commit cursor encoded as a decimal string. A profile stores separate replica, briefing and addressed-signal cursors. Acknowledging a signal cannot advance replication or another session. DTOs are defined in zack-proto.

```text
SyncPage = {mode:snapshot|delta,epoch:Seq,through:Seq,high_water:Seq,more:bool,
            cursor?:str,objects?:ReplicaRow[],frames?:Frame[]}
ReplicaRow = {kind:str,id:Id,rev:Rev,data:PublicDto}
Frame = {seq:Seq,event_ids:Id[],origin_keys?:str[],changes:Delta[],signals:Signal[]}
Delta = upsert(row:ReplicaRow) | remove(kind:str,id:Id,rev:Rev)
Hint = {through:Seq,epoch:Seq}
```

- Since zero without a page cursor starts a snapshot. Freeze the authorized non-secret view and high_water under one repeatable-read snapshot. Materialize paged results privately with a short TTL. Return an opaque actor-, connection- and epoch-bound cursor for continuation. Default 100 objects or frames, max 500. Validate epoch on each page. Stage locally, then atomically replace the replica and set through to high_water only on the last page. Earlier pages report through zero. Resume deltas strictly above that boundary.
- A delta page scans complete commits in ascending order after since up to the pinned high_water. Through is the last scanned sequence even if every row is hidden. More indicates unscanned commits. Resume from through and the supplied page cursor while present. Emit removals for tombstones. Only the originating connection sees its own operation keys. A future cursor, expired snapshot, retention gap or epoch mismatch returns cursor_expired. Replica reset is mandatory even if the client lost the stream. Require the previous epoch on nonzero sync. Keep at least 30 days of frames. Reconcile longer absences via snapshot, prime and outstanding addressed outcomes.
- The stream carries authorized hints only. SSE uses event `change`, id equal to through and JSON Hint data. WS sends the same object. Honor Last-Event-ID or since to trigger catch-up. Subscribe before checking the head to avoid a lost wake. Send keepalive every 20 s, close revoked or expired sessions and reconnect with the saved durable cursor. Hints may coalesce, repeat or disappear. Always drain sync on startup and reconnect. Backpressure drops hints and requests resync. Keep slow clients off the commit path.
- `zack prime --since last` resolves the profile's briefing cursor and fetches `prime`. Fit complete JSON under 1,500 UTF-8 bytes by shortening the page at complete records, setting more and advancing through only what was represented. Open items and unread outcomes are a bounded preview independent of the change cursor. Advance the briefing cursor after successful output. Calling prime never acknowledges work.

## Addressed delivery and local wake

`zack daemon` owns the stream. Register a local agent session through an owner-only Unix socket or an ACL-bound named pipe with peer identity checks. Registration supplies session_id, actor-bound profile, a fixed local hook executable and argv or an already-open IPC channel, and capability tags from its authorized actor profile. Persist registration and last processed sequence privately. A remote event cannot supply executable, arguments, script or a file path. Pass only a typed notification on stdin and let the adapter retrieve authorized evidence.

- Send `session.beat` on registration, state changes and every 30 s. Use working, waiting_for_human, handing_off or idle. Mark presence stale at 90 s, retaining the durable cursor. Registration and heartbeat do not imply execution permission.
- On startup read prime and drain `request.wait` from the last acknowledged cursor. On a committed approval, answer, lease or handoff promptly notify the exact registered local session without awaiting the next heartbeat. Use session binding when specified, otherwise address eligible actor sessions. Deliver a lease only to its target installation, and status to its requester. Hints contain no protected values.
- `zack wait --cursor <n>` calls `request.wait` with since=n. Subscribe before reading. Use an 8 s default, maximum 12 s and a monotonic sleep budget of `min(requested, max(0, remaining_deadline - 1 s))`. The 10 s Code Mode deadline therefore leaves at least one second for final revalidation and serialization when available. Cancel DB work, timers and subscription on disconnect. Re-read once at timeout within the deadline. Return the last safely scanned cursor on empty pages. Do not hold a DB transaction while sleeping.
- A wait returns complete commit groups, with an optional current outcome for one request or batch. A filtered wait uses a distinct cursor. No filtered read acknowledges unrelated signals. An unfiltered session wait returns an authenticated receipt binding profile, session, start, end and epoch. Reject acknowledgments that skip the durable start or exceed the receipt. Duplicate acknowledged ranges are harmless. After a retention gap, reconcile prime and request.list, then call unfiltered request.wait with since zero and session_id. For a session behind retention, return a paged recovery set of still-unacknowledged outcomes and open needs from requests and request_messages, ordered by original seq. The last page supplies a signed recovery receipt covering the gap. Repeating recovery after a crash is safe.
- For each item use (session_id,seq,ordinal) as the durable dedup key. Deliver in sequence. A successful hook must durably accept or process the event before it replies. After all items through a page succeed, persist local completion, call `request.ack` with the receipt, then persist the confirmed cursor. Keep the receipt until acknowledgment succeeds. On restart compare server acked_seq with the journal, retry unconfirmed ranges and suppress completed effects. At-least-once delivery requires an idempotent hook across process crashes. Never acknowledge a failed page. Back off with full jitter from 250 ms to 30 s and reconnect immediately on network recovery.
- Hosts without an active adapter display “Resumes next session”. Prime plus the persisted cursor recover on restart. No second signal queue or embedded model is involved.

### Answers go back to the session that asked

`zack mcp` learns which session it serves from facts: Claude Code's own registry of running processes (the session id in the environment goes stale after `/clear` and `/resume`), and the session id that Codex and OpenCode put into `_meta` of every call. Before a request is sent it writes `asks/<request>.json` in the profile, bound to this computer. It keeps one line to the listener open and names the sessions that are open on it.

- The listener follows the signals of the connection and reads each noted request with `request.list`. Answers within 1.2 s are one wake-up.
- Open Claude Code session: the text goes into its inbox through its own `zack mcp` process, which alone knows the key. Closed: `claude -p --resume`. Codex with its background process: `codex queue`, otherwise `codex exec resume`. OpenCode: a synthetic message with an id of ours, which it takes only once. The `zack mcp` process that this server started puts it in, with the address and the password it has from there. If that server ended, the message goes through the background service if one runs, else `opencode --standalone run --session` goes on with the session, after a look whether OpenCode knows it. Zack never starts the background service. A stored message is no proof, only what the agent did after it. Sessions that another program hosts are never started. Their card says that a person has to open them.
- A request that was withdrawn or expired wakes nobody and leaves no receipt. A question whose stated fallback took effect is decided, so it does.
- The text names the request and nothing else. The answer is read with the session's own authorized call.
- The intent is on disk before the effect. After a crash the client's own record decides whether the text arrived. If that record cannot be read, nothing is repeated and the owner gets a card.
- Five wake-ups in ten minutes or twenty in a row without a person's answer pause the session until its owner decides on one card.
- A session that took an issue on and ends without a Stand is started once to write it, a minute after it was closed. No person hears of that.
- A question or permission that stands in Claude Code's window for a minute becomes a card for the owner, which says on which computer to answer it. Zack never answers it. The card is withdrawn when the question is gone. Codex and OpenCode do not tell what stands in their windows.
- `session.beat` carries receipts for the card: delivered, resumed or waiting for a person, and when the session read the answer. Only the last one proves that it goes on. Receipts travel only in `agent_session` replica rows.

## Private key path and handoff example

A coding agent sees no current key in `key.list`. Open a text handoff with the existing issue, exact browser capability, domain, reason, success evidence and deadline. The browser agent claims once, awaits any release, sends progress and opens a linked takeover for human sign-in if needed. The human answers from the same card. The browser agent stores the value through hidden input.

```sh
zack keys set mail/MAIL_API_KEY
```

Deliver text, source evidence and the returned structured `key_ref`, for example `{"ref":"mail/MAIL_API_KEY","version":"1"}`. The recipient checks metadata with `key.get`, requests the exact version for the selected agent and connection, and waits on the batch ID. One approval or a one-click extension wakes that installation. Then run the verifier.

```sh
zack keys run mail/MAIL_API_KEY -- ./verify
```

The CLI resolves all refs to active leases for this installation, rejects missing, stale or colliding env names, and redeems all or none over the private channel. Set accepts up to 8,192 UTF-8 bytes without NUL from hidden TTY or private stdin. Run takes multiple refs before `--`, executes an argv vector directly, and injects values into that child environment only. Keep the parent environment unchanged. Remove inherited Zack credentials and reject dangerous runtime injection names by fixed OS policy. No plaintext in arguments, temporary files, telemetry, hooks, shell expansion or MCP. Scrub exact byte matches across stdout/stderr chunk boundaries, forward termination and preserve the exit code. Clear client buffers promptly. A deliberately untrusted child can still disclose its environment. A one-use credential uses the isolated receive path instead.

## MCP storage and budgets

Bind HTTP MCP session IDs to principal, origin and negotiated protocol. Recheck permissions per call. Enforce [the static catalogs](API_CONTRACT.md#frozen-mcp-wire-fixtures) over stdio and HTTP. Keep the stable catalog first, freeze initial workspace context and append dynamic results at the tail. Grouped and Code Mode never share a mutable tool list.

Store offloads under a random server-generated ID in a private profile directory with exclusive creation, no symlink following and mode 0600. For HTTP bind the private result to every source permission, including the scope of any listed items. The HTTP file field is `zack://results/<id>`. Authorize resources/read against original actor, connection, session, epoch and current source permissions. Serve bounded chunks via a cursor in the resource URI. For stdio return the absolute local path. Cap offloads at 16 MiB per result, expire after 15 min and purge on logout or scope change. Over limit, return too_large with a smaller pagination suggestion. Private responses bypass all offload and preview code. A client can save exported skill files only inside its selected directory, using generated relative paths.

## GitHub and Slack

An administrator associates a verified installation with a project through connector.save. Provider credentials and signing secrets are deployment vault handles, never Config fields. Validate provider account ownership, channel or repository binding and scope at setup and on each action. Only metadata appears in connector.list. Disable immediately on revocation.

**GitHub.** Verify the raw-body HMAC-SHA256 with constant-time verification before parsing. Match installation and repository IDs. Persist the unique delivery ID and safe PR fields before acknowledging. Repeated ID with changed body digest is an error. Create links only from a reviewed explicit issue-to-PR binding, recorded by the optional `link_pr` field of `issue.comment`. Verify connector, repository, PR number, project and user rights before recording the link. Ignore URLs in prose. Keep provider IDs immutable. Re-read current PR state on out-of-order deliveries. Upsert state, head SHA and URL for open, synchronize, reopen, close and merge. Ignore unknown deliveries without changing work. Apply optional configured on_open and on_merge transitions via the same issue reducer with PR evidence. Honor review, visibility and revision guards. Record a skipped transition for inspection on conflict. No branch/title parsing or implicit completion.

**Slack.** Verify timestamp within five minutes and the provider signature over the raw body before accepting challenges, events or interactive payloads. Match team and verified user mapping. Deduplicate event ID or signed action nonce. Acknowledge promptly after durable intake. Render compact links back to authenticated cards. Buttons require the original authorized human, matching digest and live version. No secret values, private issue text or direct execution of free text. Allow explicit events `issue.assigned`, `issue.review`, `issue.done`, `request.opened`, `request.answered`. Restrict requests to a verified recipient DM. Only publish workspace-safe issue metadata to an approved project channel.

**Delivery.** Insert notification_outbox rows with the domain commit. Claim work with SKIP LOCKED and bounded claim leases. Revalidate audience and connector before sending. Use a stable event and destination reference. Persist provider receipt before marking sent. Honor 429 Retry-After and back off with jitter for transient failures. Reconcile uncertain sends by provider receipt when available. Park ambiguous outcomes for review when delivery cannot be determined. Do not promise exactly-once provider delivery. Disable invalid credentials and surface a reconnect action to the admin.

## Acceptance probes

Run with synthetic credentials and two isolated profiles, then separately verify supported installed clients and live integrations. Measure cold setup to first useful brief, returning setup, phone approval and reconnect. Target under 60 s with an available mailbox. Record clicks, typed fields, retry count, elapsed time and which provider steps were simulated.

1. With no prior profile, connect through a phone-sized browser and desktop. Exercise denial, expired code, slow_down, crash after rotation and rerun. No extra prompt, duplicate config entry, duplicate daemon or leaked credential. Test all five adapters against preexisting user config.
2. With a 10 s Code Mode deadline request a 12 s wait. Confirm bounded empty response, valid cursor, cancellation cleanup and immediate event delivery during the subscribe/read race.
3. Use a new mail key, one text handoff, one takeover and one approval. Race identical requests through REST and MCP. Confirm one card, same batch, changed-input conflict, wrong-installation denial, targeted extension, version invalidation and no canary in history, logs, sync, search or files. Repeat with a one-use credential and two concurrent consumers.
4. Interrupt a listener before processing, after hook success and after server ack. Resume on the registered destination. Confirm one durable hook effect, no lost next event and truthful next-session recovery without a listener.
5. Drop a delta, reorder webhooks, replay a Slack action, revoke access during an offload and disconnect during an optimistic edit. Verify convergence, audience isolation and provider deduplication. Capture tools/list bytes before/after compaction, real request/error traces and before/after skill results per [crutch register](crutch-register.md).

