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
| GET, POST `/connect` | The form for a person who types the code by hand. It leads to the same page. |
| GET, POST `/connect/:id`, `/approve/:id` | Server-rendered sign-in and device consent or typed decision. GET only displays, and says nothing about the request before the sign-in. POST checks origin, CSRF, actor, nonce, revision and expiry. |
| GET, POST `/keys`, `/keys/collections` | A person stores a key, and makes or changes a collection. |
| GET, POST `/` | The start page. It also lists where this person and their agents are signed in, and signs one out. |
| GET, POST `/find`, `/issues/new`, `/issues/:id`, GET `/wiki/:name` | The phone companion: plain pages and forms without script. POST checks origin, CSRF and revision and runs the same operations as every other client. |
