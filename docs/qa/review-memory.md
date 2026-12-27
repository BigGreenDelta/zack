# Zack memory review

## P1

### Publishing a page exposes its private revisions and aliases

- **Evidence** [pages.rs:44](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:44), [pages.rs:310](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:310), [scope.rs:79](/home/leo/zack-v2/crates/zack-memory/src/scope.rs:79), [0001_init.sql:429](/home/leo/zack-v2/migrations/0001_init.sql:429)
- **Failure** Alice replaces a private page's title, slug and Markdown with a sanitized public revision. Bob can read the original Markdown, title and slug through either `page.get(version)` or `page.history`. History counts include the private revisions. A lookup using the old private slug now confirms that alias and resolves the public page. Versions and aliases carry no audience of their own.
- **Fix** Store the audience at creation for each version and alias. Require both the original audience and current authorization before lookup, version selection, counting or pagination. Keep private aliases reserved without resolving them for other members. Backfill legacy rows conservatively when original scope cannot be established.

### Publishing a page also publishes previously private facts and user edges

- **Evidence** [pages.rs:191](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:191), [scope.rs:29](/home/leo/zack-v2/crates/zack-memory/src/scope.rs:29), [graph.rs:12](/home/leo/zack-v2/crates/zack-memory/src/graph.rs:12), [export.rs:51](/home/leo/zack-v2/crates/zack-memory/src/export.rs:51), [memory_flows.rs:735](/home/leo/zack-v2/crates/zack-memory/tests/memory_flows.rs:735)
- **Failure** While a page is private, its owner records an open-ended fact citing that page and adds a user edge from the page to a shared page. The owner later publishes a sanitized page revision. The private fact becomes visible through `fact.list`, search and the export, and the old user edge becomes visible through graph and backlinks. The privacy test already expects the previously private fact to reappear in search.
- **Fix** Preserve the audience of the fact and the intersection of audiences at edge creation. Intersect those with current authorization in reads, search, backlink ranking, export and sync. Require explicit republication of eligible derivatives.

### A concurrent scope change can disclose a newly private revision

- **Evidence** [pages.rs:18](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:18), [pages.rs:44](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:44), [pages.rs:310](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:310), [lib.rs:97](/home/leo/zack-v2/crates/zack-core/src/lib.rs:97)
- **Failure** Bob starts reading a shared page. After the visibility query succeeds, Alice saves a new private revision with different content. The next statement in Bob's read-committed transaction can load that new title, slug and Markdown. History likewise authorizes in a separate statement from its count and version queries.
- **Fix** Set `REPEATABLE READ, READ ONLY` before the first statement of the dispatcher read transaction. Use that snapshot for authorization, data, counts, links and excerpts.

### UUID-form wiki provenance escapes private-source filtering

- **Evidence** [scope.rs:13](/home/leo/zack-v2/crates/zack-memory/src/scope.rs:13), [scope.rs:79](/home/leo/zack-v2/crates/zack-memory/src/scope.rs:79), [facts.rs:120](/home/leo/zack-v2/crates/zack-memory/src/facts.rs:120), [facts.rs:152](/home/leo/zack-v2/crates/zack-memory/src/facts.rs:152), [pages.rs:213](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:213), [pages.rs:328](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:328), [export.rs:49](/home/leo/zack-v2/crates/zack-memory/src/export.rs:49)
- **Failure** A shared fact or page proof cites a then-shared page via `wiki:<page-uuid>`, which the resolver accepts without a matching alias row. When the source becomes private, the visibility CTE recognizes its canonical ID and registered aliases but misses the stored UUID-form wiki reference. The fact and its descendants remain visible in list, search and export, and the proof remains visible in history and export.
- **Fix** Persist the canonical kind and ID returned by resolution, as graph writes already do. Canonicalize existing provenance with alias-first resolution and UUID fallback. Exclude ambiguous or unresolved legacy provenance until repaired.

### Memory authorization ignores the connection's private grant

- **Evidence** [scope.rs:13](/home/leo/zack-v2/crates/zack-memory/src/scope.rs:13), [scope.rs:116](/home/leo/zack-v2/crates/zack-memory/src/scope.rs:116), [pages.rs:171](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:171), [access.rs:117](/home/leo/zack-v2/crates/zack-core/src/access.rs:117)
- **Failure** An agent with an explicitly delegated connection still cannot read its human owner's private pages or human-created private issues in memory. An agent's unscoped installation continues to retrieve that agent's private issue and comments even when only a different installation has the private grant. The memory filter binds the actor ID and never checks which connection is calling.
- **Fix** Share the connection-aware viewer and private-audience predicate between core and memory. Resolve the owning human and use the calling connection's live grant for page, issue, comment and derived-object reads. Keep publication authority with the human owner.

### Create conflicts confirm private slugs and fact IDs

- **Evidence** [pages.rs:134](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:134), [facts.rs:127](/home/leo/zack-v2/crates/zack-memory/src/facts.rs:127), [0001_init.sql:446](/home/leo/zack-v2/migrations/0001_init.sql:446)
- **Failure** An otherwise valid new page save returns `InvalidInput` for another member's private current or historical slug and can succeed for an unused slug. In the same way, the fact ID check returns `StaleRevision` for a hidden fact ID on an otherwise valid create. Direct reads conceal both objects.
- **Fix** Separate private slug lookup and reservation from the public namespace while retaining owner-local uniqueness and an atomic public reservation on publication. Use server-issued IDs or a creator-scoped create identity for facts so callers cannot probe globally reserved IDs through creates.

### The dispatcher skips the memory sync and authorization hooks

- **Evidence** [lib.rs:139](/home/leo/zack-v2/crates/zack-core/src/lib.rs:139), [lib.rs:207](/home/leo/zack-v2/crates/zack-core/src/lib.rs:207), [sync.rs:324](/home/leo/zack-v2/crates/zack-core/src/sync.rs:324), [sync.rs:461](/home/leo/zack-v2/crates/zack-core/src/sync.rs:461), [auth.rs:324](/home/leo/zack-v2/crates/zack-core/src/auth.rs:324)
- **Failure** Direct memory writes commit without calling the memory `sync::before` and `sync::after` hooks. Page saves emit a fallback event without a page subject or upsert, and a shared-to-private save skips the epoch bump. Replicas can retain the page. A previous shared page save's receipt also has no subject for replay authorization. Its stored page and link data are returned after the page becomes private.
- **Fix** Wire the memory hooks into the normal direct write transaction. Emit the domain touches and invalidate access before commit. Store authorized result references and reproject page, endpoint and source visibility on replay.

### Sync exposes facts whose sources are currently private

- **Evidence** [facts.rs:58](/home/leo/zack-v2/crates/zack-memory/src/facts.rs:58), [access.rs:294](/home/leo/zack-v2/crates/zack-core/src/access.rs:294), [sync.rs:902](/home/leo/zack-v2/crates/zack-core/src/sync.rs:902)
- **Failure** A shared page has a fact citing another shared page. The cited page becomes private. The fact disappears from `fact.list`, but a new replica snapshot still sends the fact's text and source reference because the replica projector checks only the containing page. The same projector feeds delta upserts.
- **Fix** Share the recursive fact visibility query with replica and core access projection. Apply the source intersection before serializing facts or exposing them through related graph records.

### A visible predecessor discloses a hidden successor's ID

- **Evidence** [facts.rs:23](/home/leo/zack-v2/crates/zack-memory/src/facts.rs:23), [facts.rs:58](/home/leo/zack-v2/crates/zack-memory/src/facts.rs:58), [facts.rs:201](/home/leo/zack-v2/crates/zack-memory/src/facts.rs:201)
- **Failure** Two public facts on the same page use different sources and the second supersedes the first. After the second fact's source becomes private, history still returns its UUID in the first fact's `superseded_by` even though the second fact is hidden.
- **Fix** Project `superseded_by` only if the successor passes the same visibility predicate. Preserve the predecessor's recorded end for temporal filtering.

### Export copies credentials and case-specific material in shared text

- **Evidence** [export.rs:46](/home/leo/zack-v2/crates/zack-memory/src/export.rs:46), [export.rs:206](/home/leo/zack-v2/crates/zack-memory/src/export.rs:206), [export.rs:258](/home/leo/zack-v2/crates/zack-memory/src/export.rs:258)
- **Failure** A workspace runbook contains a pasted credential or a named customer incident. The entry renderer copies the entire procedure inline if it fits. The reference renderer copies the complete body and fact text, and can include case-specific facts sourced from a workspace-visible issue or comment. The snapshot filters page scope and fact validity but has no export classification or approval check.
- **Fix** Export reviewed portable revisions and fact fields from an explicit allowlist. Exclude case-specific content and credential-bearing fields by default, including evidence notes. Use source and content checks in the review step before allowing arbitrary Markdown into a portable bundle.

## P2

### Embedding dimensions depend on hidden rows and can change for a single-document model

- **Evidence** [search.rs:313](/home/leo/zack-v2/crates/zack-memory/src/search.rs:313), [search.rs:328](/home/leo/zack-v2/crates/zack-memory/src/search.rs:328)
- **Failure** With pgvector enabled, a model used only by a private document can make a write to a shared document return `InvalidInput`. This reveals the existence of a hidden embedding for that model. When the caller updates the model's sole document, the query excludes that document and allows the same model to change dimensions.
- **Fix** Validate against an explicit model-to-dimension registry with a defined workspace-visible audience. Enforce the dimension independently of which source rows exist or are visible.

### Escaped backtick runs and tab-indented list fences produce false wikilinks

- **Evidence** [links.rs:79](/home/leo/zack-v2/crates/zack-memory/src/links.rs:79), [links.rs:141](/home/leo/zack-v2/crates/zack-memory/src/links.rs:141), [links.rs:197](/home/leo/zack-v2/crates/zack-memory/src/links.rs:197)
- **Failure** With a backslash followed by two backticks, only the first tick is escaped. The second can open a code span closed by one later tick. The parser skips the whole opening run and extracts a wikilink from inside that span. A list item whose marker is followed by a tab and a tilde fence also generates links from its fenced body because list marker recognition only accepts spaces.
- **Fix** Derive eligible text using Markdown block and inline code boundaries. If retaining the scanner, consume only the escaped tick, use tab stops for list markers and test both cases against graph output.

### Unresolved and project-qualified links can leave stale graph edges

- **Evidence** [index.rs:54](/home/leo/zack-v2/crates/zack-memory/src/index.rs:54), [links.rs:288](/home/leo/zack-v2/crates/zack-memory/src/links.rs:288), [links.rs:384](/home/leo/zack-v2/crates/zack-memory/src/links.rs:384), [pages.rs:162](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:162)
- **Failure** An issue or comment links to a page before its alias exists. The alias creation only reprocesses page sources, so the edge stays missing. Moving an existing page out of a named project without renaming it leaves old incoming qualified edges attached, even though `page.get.links` no longer resolves them. Renaming a project revisits its new slug only.
- **Fix** Index parsed target dependencies from pages, issues and comments. On alias or project changes, re-resolve affected sources for both old and new qualified keys, updating only reserved wikilink edges.

### Backlink tie-breaking uses edge time for non-page sources

- **Evidence** [pages.rs:83](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:83), [graph.rs:144](/home/leo/zack-v2/crates/zack-memory/src/graph.rs:144)
- **Failure** Two inbound objects have one visible supporting issue each. The older supporting issue can rank first just because its edge was recorded later or rewritten with the same source revision. Only page sources use the source revision's timestamp. The final ordering also compares object kind before the stable ID.
- **Fix** Capture the supporting revision's timestamp on each edge when its source revision is bound. Sort by distinct visible sources, newest supporting revision time and stable object ID.

### Floating-point addition breaks mathematical RRF ties

- **Evidence** [search.rs:117](/home/leo/zack-v2/crates/zack-memory/src/search.rs:117), [search.rs:144](/home/leo/zack-v2/crates/zack-memory/src/search.rs:144)
- **Failure** Two hits with channel ranks `[1, 2, 8]` and `[2, 8, 1]` have the same mathematical score. Summing in channel order gives `0.04722835723395652` and `0.04722835723395651`, so their order depends on which channel supplied each rank before the reference tie-break.
- **Fix** Compare exact rational sums for ordering and round only when producing the wire score. There are at most three terms with denominators at most 160.

### Memory cursors survive ACL epoch changes

- **Evidence** [wire.rs:75](/home/leo/zack-v2/crates/zack-memory/src/wire.rs:75), [pages.rs:304](/home/leo/zack-v2/crates/zack-memory/src/pages.rs:304), [search.rs:81](/home/leo/zack-v2/crates/zack-memory/src/search.rs:81)
- **Failure** A cursor's binding includes the workspace, actor and filter, with no connection or access epoch. The same actor can resume it on a different connection or after an ACL change. Search resumes from a score assigned by the old visible candidate set, which can skip or repeat hits when visibility changes the ranks.
- **Fix** Bind cursors to the actual connection and workspace access epoch read in the query snapshot. Reject mismatches with `cursor_expired`.

### Export selection is unbounded and reference ordering uses slugs

- **Evidence** [export.rs:46](/home/leo/zack-v2/crates/zack-memory/src/export.rs:46), [export.rs:58](/home/leo/zack-v2/crates/zack-memory/src/export.rs:58), [export.rs:96](/home/leo/zack-v2/crates/zack-memory/src/export.rs:96), [mcp.rs:37](/home/leo/zack-v2/crates/zack-server/src/mcp.rs:37)
- **Failure** With no page filter, the exporter aggregates every selected page and every valid fact into one JSON value, then builds all file contents in memory. A workspace of 100 near-limit pages already supplies roughly 25 MiB of Markdown before JSON, facts and rendering overhead, beyond the MCP offload limit. A slug rename can also reorder the UUID-named files because the snapshot explicitly sorts by slug first.
- **Fix** Check page and byte budgets on the selected rows before aggregating and return `too_large` when needed. Order reference files by page ID as required by the contract.

VERDICT: REQUEST_CHANGES
