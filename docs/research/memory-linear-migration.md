# Zack v2: Memory blueprint, Linear parity, v1 migration and cutover map

Phase 0 research, 2026-12-27. These are proposals for the Design Owner, not a contract.
`v1/` below means `/home/leo/zack-internal/`. `schema.ts` means `v1/packages/core/src/db/schema.ts`.

## 0. Cutover blockers (read first)

| # | Blocker | Action before 10:00 |
|---|---|---|
| B1 | `ZACK_REQUEST_SECRET_KEY` must be the **same value** in v2, or every vault value is unreadable (`v1/packages/core/src/sealed.ts:14-19`). | Keep the Railway variable. Also carry `ZACK_PREVIOUS_REQUEST_SECRET_KEY` if set. |
| B2 | Vault AAD binds `key_workspace.identity`, `key_bundle.id`, `name`, `version` (`v1/packages/core/src/ops/key-values.ts:62-77`). | Copy these byte-identical. Never re-generate IDs or renumber versions. |
| B3 | Production Postgres may not have `pgvector`. Not checked: I had no production access. | Run `SELECT name, default_version FROM pg_available_extensions WHERE name IN ('vector','pg_trgm');` on prod. §1.3 makes `vector` optional. |
| B4 | No `railway.json`/`railway.toml` in the v1 repo, so Railway settings live in the dashboard (unverified). | Read builder, Dockerfile path, healthcheck path, deploy branch and variables from the dashboard. |
| B5 | v1 has **no private issues**, only `owner`/`member` roles and event audiences. | "Private issues" is a new feature. Imported tasks start non-private. |

---

## 1. Memory framework blueprint

### 1.1 Sources and what to take

Read from shallow clones: gbrain `8781165c` (2026-12-27), graphiti `6a2a9da` (2026-12-25).

| Pattern | Source | Take | Leave |
|---|---|---|---|
| Two-layer page: `compiled_truth` + `timeline` | gbrain `src/schema.sql:137-150`, `docs/GBRAIN_RECOMMENDED_SCHEMA.md:47-55,96,114` | Truth is rewritable synthesis; evidence is append-only rows | Timeline as a text column; we use rows |
| Body split sentinel `<!-- timeline -->` | gbrain `src/core/markdown.ts:851-895` | Use only that sentinel for Markdown import/export. A bare `---` is a horizontal rule (gbrain reports 83% truncation when it was treated as a separator) | The legacy fallbacks |
| RRF, k=60, normalise, then boost compiled truth ×2 | gbrain `src/core/search/hybrid.ts:52-53,1494-1578` | All of it | Cosine rescore, rerankers |
| Backlink boost `score*(1+0.05*ln(1+n))`, plain mentions excluded from the count | gbrain `hybrid.ts:243-283`, `schema.sql:590-603` | Same formula | |
| Bitemporal facts `valid_from/valid_until/expired_at/superseded_by` | gbrain `src/core/schema-migrations/v045-facts-hot-memory-v0-31.ts:113-148` | Same columns | Embedding column inline |
| Contradiction invalidation without deletion | graphiti `graphiti_core/utils/maintenance/edge_operations.py:804-839`, `edges.py:80-100` | Old fact older than new: `old.valid_until = new.valid_from`, set `invalidated_at`. Non-overlapping intervals untouched | LLM contradiction detection and timestamp extraction |
| RRF + graph rerankers, BFS depth ≤3 | graphiti `graphiti_core/search/search_utils.py:51,214-233` | Depth cap 3 | Neo4j, communities, MMR |
| Deterministic link extraction, strips code blocks, extractor version watermark | gbrain `src/core/link-extraction.ts` header and `:75-90` | Pure function + `extractor_version` | NER, role inference |
| raw sources → wiki → schema; `index.md`, `log.md`; ingest / query / lint | [Karpathy LLM Wiki gist](https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f) | See §1.6 | No RAG-free assumption; we have FTS |

### 1.2 Page model

```
memory_page.compiled_md   ← above the line: humans and agents edit, versioned, optimistic lock on rev
<!-- timeline -->         ← export/import sentinel only, never stored
memory_fact rows          ← below the line: append-only, sourced; only closing columns ever change
```

### 1.3 DDL (executed on `pgvector/pgvector:pg17`, see §1.7)

```sql
CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE TABLE memory_page (
  id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  slug          text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9/_-]{0,119}$'),
  kind          text NOT NULL CHECK (kind IN
                  ('note','person','company','project','repo','decision','concept','playbook','source')),
  title         text NOT NULL,
  aliases       text[] NOT NULL DEFAULT '{}',
  summary       text NOT NULL DEFAULT '',          -- one line, feeds index.md
  compiled_md   text NOT NULL DEFAULT '',
  frontmatter   jsonb NOT NULL DEFAULT '{}',
  domain        text,                              -- skill pack export key
  project_id    uuid,
  owner_id      uuid,
  private_to    uuid[],                            -- NULL = workspace
  rev           integer NOT NULL DEFAULT 1,
  extractor_version integer NOT NULL DEFAULT 0,
  verified_at   timestamptz,
  created_at    timestamptz NOT NULL DEFAULT now(),
  updated_at    timestamptz NOT NULL DEFAULT now(),
  archived_at   timestamptz,
  search tsvector GENERATED ALWAYS AS (
    setweight(to_tsvector('simple', title), 'A') ||
    setweight(to_tsvector('german', title), 'A') ||
    setweight(to_tsvector('german',  summary || ' ' || left(compiled_md, 100000)), 'B') ||
    setweight(to_tsvector('english', summary || ' ' || left(compiled_md, 100000)), 'B')
  ) STORED
);
CREATE INDEX memory_page_search  ON memory_page USING gin (search);
CREATE INDEX memory_page_title_trgm ON memory_page USING gin (lower(title) gin_trgm_ops);
CREATE INDEX memory_page_body_trgm  ON memory_page USING gin (lower(compiled_md) gin_trgm_ops);
CREATE INDEX memory_page_aliases ON memory_page USING gin (aliases);

CREATE TABLE memory_page_version (
  page_id uuid NOT NULL REFERENCES memory_page(id) ON DELETE CASCADE,
  rev integer NOT NULL,
  title text NOT NULL,
  compiled_md text NOT NULL,
  actor_id uuid NOT NULL,
  at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (page_id, rev)
);

CREATE TABLE memory_fact (
  id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  page_id        uuid NOT NULL REFERENCES memory_page(id) ON DELETE CASCADE,
  kind           text NOT NULL DEFAULT 'fact' CHECK (kind IN
                   ('fact','event','decision','preference','commitment','learning','correction','note')),
  predicate      text,                             -- e.g. 'works_at', 'status'
  statement      text NOT NULL,
  source         text NOT NULL,                    -- 'meeting:…','slack:…','pr:…','human'
  source_ref     text,
  quote          text,
  confidence     real NOT NULL DEFAULT 1.0 CHECK (confidence BETWEEN 0 AND 1),
  review         text NOT NULL DEFAULT 'accepted'
                   CHECK (review IN ('accepted','pending','rejected','reverted')),
  valid_from     timestamptz NOT NULL DEFAULT now(),   -- true in the world from
  valid_until    timestamptz,                          -- true in the world until
  recorded_at    timestamptz NOT NULL DEFAULT now(),   -- we learned it
  invalidated_at timestamptz,                          -- we learned it ended
  superseded_by  uuid REFERENCES memory_fact(id),
  actor_id       uuid NOT NULL,
  CHECK (valid_until IS NULL OR valid_until >= valid_from),
  search tsvector GENERATED ALWAYS AS (
    to_tsvector('german', statement) || to_tsvector('english', statement)) STORED
);
CREATE INDEX memory_fact_search ON memory_fact USING gin (search);
CREATE INDEX memory_fact_trgm   ON memory_fact USING gin (lower(statement) gin_trgm_ops);
CREATE INDEX memory_fact_page   ON memory_fact (page_id, valid_from DESC);
CREATE INDEX memory_fact_open   ON memory_fact (page_id, predicate) WHERE valid_until IS NULL;

-- Predicates that hold one value at a time. Everything else accumulates.
CREATE TABLE memory_single_predicate (predicate text PRIMARY KEY);
INSERT INTO memory_single_predicate VALUES ('status'),('owner'),('works_at'),('role'),('health'),('stage');

CREATE FUNCTION memory_fact_supersede() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF NEW.review <> 'accepted' OR NEW.predicate IS NULL
     OR NOT EXISTS (SELECT 1 FROM memory_single_predicate p WHERE p.predicate = NEW.predicate)
  THEN RETURN NULL; END IF;
  -- serialise writers of the same (page, predicate)
  PERFORM pg_advisory_xact_lock(hashtextextended(NEW.page_id::text || ':' || NEW.predicate, 0));
  -- older open or overlapping facts end where the new one starts
  UPDATE memory_fact o
     SET valid_until = NEW.valid_from, invalidated_at = now(), superseded_by = NEW.id
   WHERE o.page_id = NEW.page_id AND o.predicate = NEW.predicate AND o.id <> NEW.id
     AND o.review = 'accepted' AND o.valid_from < NEW.valid_from
     AND (o.valid_until IS NULL OR o.valid_until > NEW.valid_from);
  -- a late-arriving historic fact is closed by its earliest successor
  UPDATE memory_fact n
     SET valid_until = s.valid_from, invalidated_at = now(), superseded_by = s.id
    FROM (SELECT id, valid_from FROM memory_fact
           WHERE page_id = NEW.page_id AND predicate = NEW.predicate AND id <> NEW.id
             AND review = 'accepted' AND valid_from > NEW.valid_from
           ORDER BY valid_from LIMIT 1) s
   WHERE n.id = NEW.id AND (n.valid_until IS NULL OR n.valid_until > s.valid_from);
  RETURN NULL;
END $$;
CREATE TRIGGER memory_fact_supersede AFTER INSERT OR UPDATE OF review ON memory_fact
  FOR EACH ROW EXECUTE FUNCTION memory_fact_supersede();

CREATE TABLE memory_edge (
  id           bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  from_page_id uuid NOT NULL REFERENCES memory_page(id) ON DELETE CASCADE,
  to_page_id   uuid REFERENCES memory_page(id) ON DELETE CASCADE,  -- NULL = wanted link
  raw_target   text NOT NULL,
  rel          text NOT NULL DEFAULT 'mentions' CHECK (rel IN
                 ('mentions','relates','works_at','member_of','owns','part_of',
                  'repo_of','decides','depends_on','supersedes')),
  origin       text NOT NULL CHECK (origin IN ('wikilink','frontmatter','manual','system')),
  context      text NOT NULL DEFAULT '',
  created_at   timestamptz NOT NULL DEFAULT now(),
  UNIQUE (from_page_id, raw_target, rel, origin)
);
CREATE INDEX memory_edge_to   ON memory_edge (to_page_id, rel);
CREATE INDEX memory_edge_from ON memory_edge (from_page_id);
```

Optional migration, applied only if `vector` is available. A separate table keeps the base schema keyless and allows several models:

```sql
CREATE EXTENSION IF NOT EXISTS vector;
CREATE TABLE memory_embedding (
  page_id uuid NOT NULL REFERENCES memory_page(id) ON DELETE CASCADE,
  chunk_no integer NOT NULL,
  chunk_text text NOT NULL,
  text_hash text NOT NULL,            -- md5(chunk_text); mismatch = stale, re-embed
  model text NOT NULL,
  dims integer NOT NULL,
  embedding vector NOT NULL,
  embedded_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (page_id, model, chunk_no),
  CHECK (vector_dims(embedding) = dims)
);
-- one partial HNSW index per dimension in use
CREATE INDEX memory_embedding_1536 ON memory_embedding
  USING hnsw ((embedding::vector(1536)) vector_cosine_ops) WHERE dims = 1536;
```

Embeddings arrive from outside (`PUT /api/memory/{page}/embeddings`, pushed by an agent or worker). The server calls no model.

### 1.4 Hybrid search SQL (RRF)

Parameters: `$1` query text, `$2` viewer actor id, `$3` limit, `$4` include archived.
Keyless variant, complete and runnable:

```sql
-- name: search_keyless
WITH q AS (
  SELECT websearch_to_tsquery('german',  $1::text)
      || websearch_to_tsquery('english', $1::text)
      || websearch_to_tsquery('simple',  $1::text) AS ts,
         lower($1::text) AS s
),
visible AS NOT MATERIALIZED (
  SELECT * FROM memory_page p
   WHERE ($4::bool OR p.archived_at IS NULL)
     AND (p.private_to IS NULL OR $2::uuid = ANY (p.private_to))
),
fts AS (
  SELECT p.id, row_number() OVER (ORDER BY ts_rank_cd(p.search, q.ts, 32) DESC, p.id) AS r
    FROM visible p, q WHERE p.search @@ q.ts
   ORDER BY r LIMIT 50
),
trgm AS (
  SELECT p.id, row_number() OVER (ORDER BY
           greatest(word_similarity(q.s, lower(p.title)),
                    word_similarity(q.s, lower(p.compiled_md)) * 0.8) DESC, p.id) AS r
    FROM visible p, q
   WHERE q.s <% lower(p.title) OR q.s <% lower(p.compiled_md) OR q.s = ANY (p.aliases)
   ORDER BY r LIMIT 50
),
fact AS (
  SELECT page_id AS id, row_number() OVER (ORDER BY max(score) DESC, page_id) AS r
    FROM (SELECT f.page_id, ts_rank_cd(f.search, q.ts, 32) AS score
            FROM memory_fact f, q
           WHERE f.search @@ q.ts AND f.review = 'accepted'
             AND (f.valid_until IS NULL OR f.valid_until > now())) x
    JOIN visible v ON v.id = x.page_id
   GROUP BY page_id
   ORDER BY r LIMIT 50
),
fused AS (
  SELECT id, sum(w / (60 + r)) AS rrf, array_agg(arm ORDER BY arm) AS arms
    FROM (SELECT id, r, 1.0 AS w, 'fts'  AS arm FROM fts
          UNION ALL SELECT id, r, 0.8, 'trgm' FROM trgm
          UNION ALL SELECT id, r, 0.9, 'fact' FROM fact) u
   GROUP BY id
)
SELECT p.id, p.slug, p.kind, p.title, f.arms,
       (f.rrf / max(f.rrf) OVER ())
         * (1 + 0.05 * ln(1 + b.n))
         * CASE WHEN lower(p.title) = q.s OR p.slug = q.s OR q.s = ANY (p.aliases)
                THEN 2.0 ELSE 1.0 END AS score,
       ts_headline('german', left(p.compiled_md, 20000), q.ts,
                   'MaxFragments=2,MaxWords=25,MinWords=8') AS snippet
  FROM fused f
  JOIN memory_page p ON p.id = f.id
  CROSS JOIN q
  CROSS JOIN LATERAL (SELECT count(DISTINCT e.from_page_id) AS n
                        FROM memory_edge e
                        JOIN visible src ON src.id = e.from_page_id
                       WHERE e.to_page_id = p.id AND e.rel <> 'mentions') b
 ORDER BY score DESC, p.id
 LIMIT $3;
```

Notes:
- `ts_headline` output is not HTML-safe. Escape before rendering (use `StartSel`/`StopSel` sentinels).
- `<%` uses `pg_trgm.word_similarity_threshold` (default 0.6). For typo tolerance run `SET LOCAL pg_trgm.word_similarity_threshold = 0.45;` in the search transaction.
- v1 pages have no wikilink relations other than `mentions`, so backlink boost is neutral until typed edges exist. If that is unwanted, count plain wikilinks too and exclude only auto-detected mentions.
- Compiled truth vs facts: gbrain boosts truth ×2 because both are chunks in one list. Here they are separate arms, so the arm weights (1.0 vs 0.9) replace that boost.

Vector upgrade: when the request carries `$5::vector(1536)` and `$6` model, and `memory_embedding` exists, Rust appends one CTE and one `UNION ALL` branch. Two query strings, chosen at startup by `to_regclass('memory_embedding')`; a static query cannot reference a missing table.

```sql
-- name: vec_arm  (insert before "fused")
vec AS (
  SELECT page_id AS id, row_number() OVER (ORDER BY min(d), page_id) AS r
    FROM (SELECT e.page_id, e.embedding::vector(1536) <=> $5::vector(1536) AS d
            FROM memory_embedding e
           WHERE e.dims = 1536 AND e.model = $6
           ORDER BY e.embedding::vector(1536) <=> $5::vector(1536) LIMIT 100) n
    JOIN visible v ON v.id = n.page_id
   GROUP BY page_id
   ORDER BY r LIMIT 50
)
-- in "fused": UNION ALL SELECT id, r, 1.0, 'vec' FROM vec
```

HNSW filters after the index scan, so restrictive visibility can return fewer than 50. With pgvector ≥0.8 use `SET LOCAL hnsw.iterative_scan = relaxed_order`.

The same RRF shape serves issue search (`⌘K`): arms = `fts(title, body)`, `trgm(title)`, `fts(comments)`, plus an exact `ZCK-123`/number match pinned first.

### 1.5 Graph

Deterministic extraction on every save, in one transaction with the page write:

| Input | Result |
|---|---|
| `[[slug]]`, `[[slug\|label]]`, `[[Title or alias]]` | `rel='mentions'`, `origin='wikilink'` |
| `[[works_at::acme]]` or frontmatter `works_at: [[acme]]` | typed edge |
| Markdown link `…/wiki/<slug>` (v1 format, `v1/packages/core/src/wiki-links.ts:6-30`) | wikilink |
| `ZCK-42`, `owner/repo#12` | issue/PR reference (store in an `issue_ref` table) |
| anything inside code spans or fences | ignored |

Resolution order: exact slug → exact lower(title) → alias → unresolved (`to_page_id NULL`, a "wanted page"). On page create or rename, re-resolve `WHERE to_page_id IS NULL AND lower(raw_target) IN (new slug, title, aliases)`.

Neighbourhood, depth ≤3, cycle-safe (`$1` page, `$2` viewer, `$3` depth):

```sql
-- name: graph_walk
WITH RECURSIVE walk(id, depth, path) AS (
  SELECT $1::uuid, 0, ARRAY[$1::uuid]
  UNION ALL
  SELECT n.id, w.depth + 1, w.path || n.id
    FROM walk w
    JOIN LATERAL (SELECT to_page_id AS id FROM memory_edge WHERE from_page_id = w.id AND to_page_id IS NOT NULL
                  UNION SELECT from_page_id FROM memory_edge WHERE to_page_id = w.id) n ON true
    JOIN memory_page p ON p.id = n.id
     AND p.archived_at IS NULL AND (p.private_to IS NULL OR $2::uuid = ANY (p.private_to))
   WHERE w.depth < least($3::int, 3) AND NOT n.id = ANY (w.path)
)
SELECT id, min(depth) AS depth FROM walk GROUP BY id ORDER BY 2, 1 LIMIT 200;
```

### 1.6 Operations, lint and domain-to-skill export

| Op | Behaviour |
|---|---|
| `memory.ingest` | Store raw source (immutable), agent writes facts + rewrites compiled truth with `rev` check, extractor updates edges |
| `memory.search` / `get` / `graph` | §1.4, §1.5 |
| `memory.fact.add` / `retract` | Append; retract sets `review='reverted'`, never `DELETE`. A retract of a superseding fact must reopen the rows where `superseded_by = it` |
| `memory.lint` | SQL only, no model (below) |
| `index.md`, `log.md` | Generated views, never stored. Log line format `## [2026-04-02] ingest \| Title` |

Lint checks (Karpathy's list, restricted to what SQL can decide): orphans (no inbound edge), wanted pages (`to_page_id IS NULL` grouped by target), stale truth (`EXISTS fact.recorded_at > page.updated_at`), unverified beyond N days, two open facts with the same single-valued predicate, facts without `source_ref`. Semantic contradictions and data gaps are left to external agents, which get these results as input.

Domain-to-skill export, `GET /api/memory/skills/{domain}.tar.gz`, deterministic (sorted by slug, no timestamps, so the hash is stable):

```
<domain>/
  SKILL.md              # frontmatter: name: <domain>, description: "<domain page summary>. Use when …"
                        # body: domain page compiled_md, rules, table of reference files
  references/index.md   # - [title](<slug>.md): summary
  references/<slug>.md  # frontmatter (slug, kind, aliases, rev) + compiled_md
                        # + "<!-- timeline -->" + "- 2026-05-01 [source] statement" (open accepted facts)
```

Selection: `domain = $1 AND archived_at IS NULL AND private_to IS NULL`. Private pages never leave through a pack. Keep `SKILL.md` under about 500 lines and push detail into `references/`.

### 1.7 What was verified

The DDL, both search statements (keyless and vector arm), the supersede trigger and the graph walk were run on a throwaway `pgvector/pgvector:pg17` container (`vector 1.0.0`, `pg_trgm 1.6`). The existing `zack-v2-pg` container was not written to. No load or relevance testing was done; the arm weights are starting values.

---

## 2. Linear parity checklist

Shortcut evidence: **[D]** read in Linear docs today, **[3]** third-party shortcut sites, **[M]** my own recall, unverified. Confirm [3]/[M] in Linear with `?` before claiming parity. Fetched: [triage](https://linear.app/docs/triage), [assigning](https://linear.app/docs/assigning-issues), [agent interaction](https://linear.app/developers/agent-interaction.md). The docs pages for peek, select, relations and priority returned 404.

### 2.1 Features

- [ ] **Inbox**: notifications for assign, mention, comment, status, review; read/unread, snooze, delete
- [ ] **Triage**: separate status category for unaccepted issues; accept, decline, duplicate, snooze
- [ ] **My Issues**: tabs Assigned, Created, Subscribed, Activity
- [ ] **All Issues / Active / Backlog**
- [ ] **Issue**: title, Markdown body, `ZCK-n` id, status, assignee, priority, labels, project, milestone, cycle, due date, estimate (optional), activity feed, comments with threads, attachments
- [ ] **Projects**: lead, members, status (planned, started, paused, completed, canceled), health `on_track/at_risk/off_track` + dated updates, target date, milestones with progress, Sales/Product side (`schema.ts:112` `side`), roadmap timeline view
- [ ] **Cycles** (optional, off by default): auto-rollover of unfinished issues
- [ ] **Sub-issues**: `parent_id`, progress ring, create from parent, cycle prevention
- [ ] **Relations**: `blocks` / `blocked_by` (one stored row, two views), `relates`, `duplicate` (moves the issue to canceled)
- [ ] **Priority**: none, urgent, high, medium, low. Sort order urgent→low, none last
- [ ] **Labels**: coloured, optional groups (one per group)
- [ ] **Filters and saved views**: filter by any property; group, order, display options; views private or shared; URL-addressable
- [ ] **List and Board**, same filter model
- [ ] **Peek** with `Space`, moving selection updates it
- [ ] **Multi-select + bulk bar**
- [ ] **Drag and drop**: status, order (fractional `sort_key`), project, cycle
- [ ] **Context menu** with the same command registry as `⌘K`
- [ ] **`⌘K` palette**: context-aware actions, navigation, search
- [ ] **GitHub PR sync**: link by branch name, `ZCK-n` in title, or `Fixes ZCK-n` in body; draft/open → In Progress, review requested → In Review, merged → Done; verify `X-Hub-Signature-256`; dedupe on `X-GitHub-Delivery`; `Ref ZCK-n` links without closing
- [ ] **Private issues**: `private_to uuid[]`, enforced in every read path (lists, search, counts, events, live stream, push text, exports)
- [ ] **Undo** (`⌘Z`) and optimistic updates

### 2.2 Keyboard map

| Keys | Action | Evidence |
|---|---|---|
| `⌘K` / `Ctrl+K` | Command palette | D |
| `?` (Shift+/) | Shortcut help | 3 |
| `C` | Create issue | M |
| `⌘Enter` / `⌘⇧Enter` | Submit / submit and create another | M / D |
| `/` | Search | M |
| `G I`, `G M`, `G T`, `G A`, `G B`, `G C`, `G P`, `G S` | Inbox, My Issues, Triage, Active, Backlog, Cycles, Projects, Settings | 3 |
| `J`/`K`, `↑`/`↓` | Move focus | M |
| `Enter` / `Esc` | Open / back, clear selection | M |
| `Space` | Peek | 3 |
| `X` | Select focused issue | D |
| `⇧↑`/`⇧↓`, `⌘A` | Extend selection, select all | M |
| `S`, `P`, `L` | Status, priority, labels | M |
| `A` / `I` | Assign / assign to me | D |
| `⇧P`, `⇧M`, `⇧C`, `⇧D`, `⇧E` | Project, milestone, cycle, due date, estimate | M |
| `⌘⇧O` | Create sub-issue | M |
| `M` then `B` / `X` / `R` | Blocked by / blocking / related | M |
| `M M` | Mark duplicate | D (triage) |
| `1`, `2`, `3`, `H` | Triage accept, decline, duplicate, snooze | D |
| `H`, `U`, `Backspace` | Inbox snooze, read/unread, delete | M |
| `F`, `⇧V`, `⌘B` | Filter, display options, list/board | M |
| `⌘.`, `⌘⇧,`, `⌘⇧.` | Copy ID, URL, git branch name | M |
| `⌘⌫` | Delete issue | M |

Rules: single-letter keys are inactive in inputs, editors and IME composition; `G x` chords time out after about 1 s; every action lives in one registry that feeds keys, palette, context menu and bulk bar.

### 2.3 AgentSession model (from Linear's developer docs)

- States: `pending, active, awaitingInput, complete, error, stale`, derived from the last activity, never set by the agent.
- Activities: `thought{body}`, `action{action,parameter,result?}`, `elicitation{body}`, `response{body}`, `error{body}`, `prompt{body}` (humans only). Only `thought` and `action` may be `ephemeral`.
- Timing: webhook answered in 5 s; first activity or `externalUrls` within 10 s; stale after 30 min of silence, recoverable by a new activity.
- `plan: [{content, status: pending|inProgress|completed|canceled}]`, replaced whole.
- `externalUrls: [{label,url}]`, unique by url.
- On delegation, move an unstarted issue to the first `started` status. Keep the human assignee and set a separate `delegate_id`.

```sql
CREATE TABLE agent_session (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  issue_id uuid NOT NULL, agent_id uuid NOT NULL, created_by uuid NOT NULL,
  state text NOT NULL DEFAULT 'pending'
    CHECK (state IN ('pending','active','awaitingInput','complete','error','stale')),
  plan jsonb NOT NULL DEFAULT '[]', external_urls jsonb NOT NULL DEFAULT '[]',
  created_at timestamptz NOT NULL DEFAULT now(), last_activity_at timestamptz
);
CREATE TABLE agent_activity (
  seq bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  session_id uuid NOT NULL REFERENCES agent_session(id) ON DELETE CASCADE,
  type text NOT NULL CHECK (type IN ('thought','action','elicitation','response','error','prompt')),
  content jsonb NOT NULL, ephemeral boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL DEFAULT now(),
  CHECK (NOT ephemeral OR type IN ('thought','action'))
);
```

Name clash: v1 already has an `agent_session` table (Slack thread journal, `schema.ts:1542`). Do not copy it into this one.

### 2.4 OUT

`Ideen` (all `idea*`, `assumption`, `experiment`, `evidence`, `playbook` idea table), `Asse` (`asset*`, `portfolio*`, `win`), routines, Clockify and time tracking (`time_*`, `client`, rates, budgets), built-in AI chat and sparkles (`ai_tier`, `ai_usage`, AI settings, server-side model calls).

---

## 3. v1 → v2 migration

### 3.1 Method

1. `pg_dump -Fc` the production DB. This is the rollback.
2. Restore into a **new** database for v2. Rename v1's `public` to `v1` (`ALTER SCHEMA public RENAME TO v1; CREATE SCHEMA public;`), recreate extensions, run v2 migrations, then `INSERT INTO public.… SELECT … FROM v1.…` in one transaction.
3. Never migrate in place in the live database. v1 stays bootable for rollback.
4. Freeze v1 writes before the final dump, otherwise later writes are lost.

Keep all UUIDs. Keep `task.num`, then reset the identity:
`SELECT setval(pg_get_serial_sequence('issue','num'), greatest((SELECT max(num) FROM issue), 1));`

v1 enum types live in `v1` after the rename; cast with `::text`.

### 3.2 Identity and access

| v1 table (`schema.ts`) | Columns | v2 handling |
|---|---|---|
| `user` :30 | id(text), name, email UNIQUE, email_verified, image, created_at, updated_at | Copy. `id` is text, not uuid |
| `session` :43, `verification` :92 | | Skip. Everyone signs in again |
| `account` :63 | provider and token columns | Skip unless v2 adds OAuth social login (check row count; v1 signs in by email code) |
| `actor` :398 | id, kind(human/agent), handle UNIQUE, name, user_id→user, owner_id→actor, role(owner/member), color, slack_user_id UNIQUE, disabled_at, removed_at, invite_email (unique on lower), language, capability_profile, action_policy, autonomy_preset, work_from, wake_enabled, wake_after, worker_delivery, run_default, workspace_run_default, created_at | Copy identity columns through language. Keep the agent jsonb in `actor.legacy jsonb`. Skip rate and capacity columns. Include disabled and removed actors (FK targets) |
| `invitation` :3127 | email, actor_id, invited_by, token_hash, expires_at, issued_at, sent_at, failed_at, language, created_actor | Copy open ones or re-invite |
| `removed_login` :469 | email | **Copy**, or removed people can sign in again |
| `api_token` :474 | id, actor_id, name, prefix UNIQUE, token_hash, last_used_at, revoked_at, app_session, created_at | Copy all. Existing CLI tokens keep working, see below |
| `agent_connection` :3364 | client_id→oauth_client, owner_id, agent_id, wake_enabled, scopes[] (`zack:read/work/admin`), capabilities[], hooks, expires_at, last_used_at, revoked_at, grant_hash, replaces_connection, issued_at | Copy rows for history and attribution. OAuth tokens (`jwks`, `oauth_*`, `device_code` :3159-3362) are Better Auth internals: recommend agents reconnect. Add `client_id` without FK |
| `pairing_code` :3425, `harness_session`/`session_*`/`relay_*` :3445-3606 | | Skip (ephemeral) |
| `workspace_settings` :378, `workspace_area` :313 | default_language; area flags | Copy language; areas optional |

**API token format** (`v1/packages/core/src/ops/people.ts:253,277-297,578-583`): `zk_` + base64url(32 random bytes) without padding (43 chars). `prefix` = first 15 chars. `token_hash` = lowercase hex SHA-256 of the whole token. Verify: regex `^zk_[A-Za-z0-9_-]{43}$`, look up by prefix, constant-time compare. Also check revoked, actor disabled, and the 30-day idle expiry of `app_session` tokens.

### 3.3 Work

| v1 table | Columns | v2 mapping |
|---|---|---|
| `project` :505 | id, slug UNIQUE, name, tier(firma/produkt/beratung), parent_id, focus(sales/produkt), health, status_text, status_at, status_by, color, sort, archived_at, note, dormant_at, last_activity_at, external_ref, created_at | Copy all of these. `focus`→`side`. If `status_text` set, seed one project update. Skip client_id, billable, rate, budget columns. Milestones are new (no v1 source) |
| `task` :616 | id, num, title, body, project_id, side, weight(big/hard/easy), priority(low/mid/high), status, assignee_id, assigned_by, assignment_taken_at, creator_id, planned_on, due_on, expires_at, tags[], done_at, trashed_at, updated_at, created_at, from_meeting, unconfirmed, approved_by, approved_at, source_id, playbook_doc_id, import_id, previous_run, uncertain_run_id, run_preference | Core columns → `issue`. `tags`→`label` + `issue_label` |
| `task` question/progress fields | multiple, selections, options, asked_by, answer, answer_by, blocker, stand(jsonb goal/done/next/where/open/by/at), clarifications(jsonb) | `issue.legacy jsonb`. Also render `stand`, open `blocker` and `answer` as comments so they are visible |
| `task` dropped | idea_id, experiment_id | Skip |
| `task_link` :803 | id, from_id, to_id, kind(blocks/relates), created_by, created_at | Copy. `from blocks to`. No duplicate or parent data in v1 |
| `comment` :825 | id, task_id, author_id, kind(comment/blocker/suggestion/answer), body, from_meeting, patch, resolved_at, resolved_by, created_at | Copy; keep kind |
| `file` :1489 | id, name, mime, size(≤10 MiB), data bytea, deleted_at, owner_only, created_by, created_at | **Copy** (blobs live in Postgres, no volume). Preserve `owner_only` |
| `source` :547 | kind, title, text, meta, occurred_at, project_id, created_by, status, error, handed_off_at, voice_file_id | Copy (FK target of tasks and timeline); they become memory `source` material |
| `event` :1292 | at, actor_id, via, op, proposed, entity, entity_id, before, after, changes, reverts_id, summary, audience | Copy read-only as `v1_event` for issue history. **Honor `audience`** (NULL = workspace, else only listed actors) |
| `inbox_item` :1154 | actor_id, kind, request_id, task_id, comment_id, snoozed_until, cleared_at, title, meta, … | Skip, or copy only uncleared rows with a task_id |
| `request` :1012 | questions, approvals, hand-overs | Not in scope. Keep the dump; optionally copy open ones as comments |

Status: `draft→triage`, `backlog→backlog`, `todo→todo`, `doing→in_progress`, `review→in_review`, `done→done`, `trash→canceled` + `deleted_at = trashed_at`.
Priority: `high→high`, `mid→medium`, `low→low`. v1 defaults every task to `mid` (`schema.ts:631`), so `mid→none` is the alternative. **Design Owner decides.**

### 3.4 Docs, timeline, memory

| v1 table | Columns | v2 mapping |
|---|---|---|
| `doc` :1350 | id, slug, title, body_md, project_id, parent_id, sort, created_by, updated_by, updated_at, archived_at, kind(note/entity/playbook), entity_type, owner_id, draft, fixed, stand_md(+updated_at/by), stand_sources[], agent_notes(+at/by), verified_at, verified_by, verify_every_days, stale_flagged_at, fact_checked_at, fact_flag, faded_at, aliases[], playbook, import_id, created_at | `memory_page` with the same id. `compiled_md` = `stand_md` + `body_md` (under `## Details` when both exist) + `agent_notes` (under `## Agent notes`). `summary` = first line of stand. `kind`: note/playbook as is; entity → `entity_type` mapped to person/company/…, else concept. Rest → `frontmatter` |
| `doc_version` :1422 | doc_id, title, stand_md, agent_notes, body_md, actor_id, at | `memory_page_version`, `rev = row_number() OVER (PARTITION BY doc_id ORDER BY at, id)`, same body composition; set `memory_page.rev = count + 1` |
| `doc_entry` :2756 | doc_id, at, kind(note/decision/learning/correction), text, source, source_ref, quote, said_by, status, confidence, review_state, reviewed_by/at, import_id, superseded_by_id, actor_id | `memory_fact`: valid_from=at, recorded_at=created_at, statement=text, review=review_state, superseded_by=superseded_by_id, valid_until=successor.at. Insert first with NULL superseded_by, then update (self FK). `said_by`, `status` → append to source_ref or drop |
| `doc_link` :2797 | from_doc_id, target_kind(doc/project/task), target_doc_id/project_id/task_id, raw_target, label | Do not copy; re-run the extractor over all pages |
| `doc_pin` :1442 | doc_id, actor_id | `favorite` |
| `doc_suggestion` :2826 | proposals | Copy unresolved only, or skip |
| `timeline_entry` :1456 | id, project_id, at, kind(meeting/call/mail/slack/commit/milestone/decision/note/done/feedback), level 1-3, title, body, source_id, task_id, actor_id, created_at | Keep as `timeline_entry` 1:1 (project/issue activity). Do not force into facts: it has no page |
| `memory_settings`, `memory_import`, `memory_digest`, `memory_upkeep_run` :2694-2905 | | Skip |

### 3.5 Vault (`key_*`), exact format

Tables: `key_workspace` :2906 (singleton, identity uuid), `key_group` :2915 (name, members uuid[]), `key_bundle` :2921 (id, owner_id, name UNIQUE, purpose, variables[], rotation_url, machines[], roles[], groups uuid[], always_ask, aliases jsonb, low_risk, revision, standing uuid[], rules jsonb, archived_at, created_at), `key_version` :3014 (id, bundle_id, name, version, ciphertext text, wrapped text, created_at; UNIQUE(bundle_id,name,version); at most 3 retained), `key_access` :3029 (audit), `key_lease` :2946 (time-boxed grants: skip, they expire), `ssh_registration` :3002 (points to `request`; skip or copy without FK).
Copy `key_workspace`, `key_group`, `key_bundle`, `key_version`, `key_access` verbatim.

Envelope encryption (`sealed.ts:20-35`, `key-values.ts:62-150`):

```
KEK        = base64_decode(ZACK_REQUEST_SECRET_KEY)                 -- exactly 32 bytes
DEK        = random 32 bytes per version
AAD(p)     = UTF-8 of compact JSON ["zack-keys-v1", workspace.identity, bundle_id, name, version, p]
wrapped    = base64std( nonce(12) || tag(16) || AES-256-GCM(KEK, nonce, DEK,   AAD("key"))   )
ciphertext = base64std( nonce(12) || tag(16) || AES-256-GCM(DEK, nonce, value, AAD("value")) )
```

The **tag comes before the ciphertext**. RustCrypto `aes-gcm` expects `ct || tag`, so reorder:

```rust
fn unseal(key: &[u8; 32], aad: &[u8], sealed: &str) -> Result<Vec<u8>, VaultError> {
    let b = STANDARD.decode(sealed)?;
    if b.len() < 28 { return Err(VaultError::Format); }
    let (nonce, rest) = b.split_at(12);
    let (tag, ct) = rest.split_at(16);
    let msg = [ct, tag].concat();
    Aes256Gcm::new(key.into())
        .decrypt(Nonce::from_slice(nonce), Payload { msg: &msg, aad })
        .map_err(|_| VaultError::Auth)
}
// AAD: serde_json::to_vec(&("zack-keys-v1", space, bundle_id, name, version as i32, purpose))
// UUIDs lowercase hyphenated; version is a JSON number.
```

On KEK failure, try `ZACK_PREVIOUS_REQUEST_SECRET_KEY`. Zeroize DEKs.

Test vector, generated with Node from synthetic keys (KEK = 32×`0x01`, DEK = 32×`0x02`, nonces 12×`0x03` / 12×`0x04`):

```
AAD        ["zack-keys-v1","00000000-0000-4000-8000-00000000000a","00000000-0000-4000-8000-00000000000b","DATABASE_URL",1,"key"]
wrapped    AwMDAwMDAwMDAwMDgolTpMjnGXOcVY+iuOxuRvpjFpj9hjVrr/7kZc4bJqq6MaNPhc3AsK4Sv0SoSIRx
ciphertext BAQEBAQEBAQEBAQELda4AhYYjahHxD6uCGEjyGwpvWKRZuo7/jU=     -- AAD purpose "value", plaintext hello-zack
```

Cutover acceptance: a v2 command unseals **every** `key_version` row and reports only counts, never values.

Two other encrypted formats:
- `request_secret` :1135: same byte layout, direct with the KEK, AAD = `id:requestId:recipientId:expiresAtISO` (`ops/request-secrets.ts:16-25`, millisecond `Z` form). Short-lived one-time values: **skip**.
- Connection secrets (`meetings/credentials.ts:13-60`): `v1.<iv>.<tag>.<data>` base64url, AES-256-GCM, key = HKDF-SHA256(ikm=`BETTER_AUTH_SECRET`, salt=`zack`, info=`zack-connection-v1`, 32). Only for `meeting_connection` :2231. Skip unless meetings return; keep `BETTER_AUTH_SECRET` anyway until decided.

### 3.6 Slack, push, and the rest

| v1 | Handling |
|---|---|
| `actor.slack_user_id`, `slack_member` :1622 (actor_id, slack_user_id, digest, updated_at) | Copy both |
| `slack_post` :1616 (key, channel, ts) | Copy: it is the dedupe outbox; dropping it can re-post |
| `slack_job` :1512, `agent_session`/`agent_action`/`agent_receipt` :1542-1615 | Skip after draining jobs |
| `push_subscription` :1204 (actor_id, endpoint UNIQUE, p256dh, auth, device) | Copy. Works only with the **same VAPID keys** and same origin. The v2 service worker must be served at the same scope/path |
| `crm_contact` :3606, `crm_interaction` :3668 | **Not in the include or skip list.** Sales data entered by people. Recommend copying as tables (FKs: project, task, meeting, actor; make `meeting_id` plain uuid). Owner decides |
| `meeting*`, `meet_space` :2231-2405 | Not listed. Skip, keep dump |
| `worker*`, `agent_run` :700-800, `agent_signal`, `run_signal_receipt` :1230-1290, `idempotency_key` :2406 | Skip. Optionally render final run summaries as comments |
| `idea*`, `assumption`, `playbook`, `experiment`, `evidence` :1720-1990; `asset*`, `portfolio*`, `win` :2013-2130; `routine*` :2134-2200; `time_*` :321, :859-1010, :2425-2690; `client` :295; `ai_*`, `workspace_setting` :3081-3125 | **Skip** |

Verification after copy: row counts per table; `max(num)`; no orphan FKs; vault unseal-all; one old `zk_` token authenticates; 10 doc pages compared by eye.

---

## 4. Railway and Docker

### 4.1 v1 today (`v1/Dockerfile`, `v1/docs/deploy.md`)

- Multi-stage; the **last** stage is the web app (`node:24-slim`, `USER node`, `EXPOSE 3000`, `CMD node .output/server/index.mjs`, installs ffmpeg). Earlier stages build the CLI and a runner image.
- Listens on `PORT`. Health: `GET /api/health` → `{"status":"ok","meta":{"version","commit"}}`, only after migrations finish (`apps/web/src/server/http.server.ts:559-566`, `runtime.server.ts:47-60`).
- Migrations run at startup under `pg_advisory_lock(60217001)` (`packages/core/src/db/index.ts`). Sets `jit = off` on the database.
- **No persistent volume** for the web service: all state, files included, is in Postgres.
- Single instance only (in-process live events and timers). Proxy appends `X-Forwarded-For`.
- Build args: `ZACK_GIT_SHA`, `RAILWAY_GIT_COMMIT_SHA`, `ZACK_CLI_PACKAGE_NAME`.
- Production compose example uses `postgres:18`; the v2 dev DB is pg17. Restoring a pg18 dump into pg17 is not supported, so check the prod major version.

### 4.2 v2 requirements

```dockerfile
FROM rust:1-slim AS build
WORKDIR /app
COPY . .
ARG RAILWAY_GIT_COMMIT_SHA
RUN cargo build --locked --release -p zack-server
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/zack-server /usr/local/bin/zack-server
USER 65532
CMD ["zack-server"]
```

- Bind `0.0.0.0:$PORT` (fallback 3000). Keep `/api/health` with the same JSON shape.
- Handle SIGTERM; one replica. Compile assets into the binary.

| Variable | v2 |
|---|---|
| `PORT`, `DATABASE_URL` | Required |
| `ZACK_REQUEST_SECRET_KEY` (+ `ZACK_PREVIOUS_…`) | Required, unchanged (B1) |
| `BETTER_AUTH_URL` | Public origin (cookies, links, OAuth metadata) |
| `BETTER_AUTH_SECRET` | Keep (connection secrets) |
| `ZACK_ALLOWED_EMAILS` / `ZACK_ALLOWED_DOMAINS`, `RESEND_API_KEY`, `RESEND_FROM` | Email sign-in |
| `VAPID_PUBLIC_KEY`, `VAPID_PRIVATE_KEY`, `VAPID_SUBJECT` | Unchanged for push |
| `SLACK_SIGNING_SECRET`, `SLACK_BOT_TOKEN`, `SLACK_TEAM_ID`, `SLACK_APP_ID` | If Slack ships |
| `ZACK_DOWNLOADS_URL`, `ZACK_TZ` | Desktop downloads, day boundaries (default `Europe/Berlin`) |
| GitHub webhook secret | New |
| `ANTHROPIC_/OPENAI_/MISTRAL_/CLOUDFLARE_*`, `CLOCKIFY_*` | Drop |

Installed v1 clients also call `/api/v1/*`, `/mcp`, `/mcp.readonly`, `/mcp.code`, `/cli/{artifact}`, `/install.sh`, `/install.ps1`, `/.well-known/oauth-*` (`v1/apps/web/src/routes/`). Anything v2 omits breaks on cutover: announce it or serve a clear 410.

### 4.3 Desktop release pipeline

`v1/.github/workflows/`: `ci.yml`, `runner-service.yml` (manual), `desktop-release.yml`:
- On push to `main` (or manual), self-hosted runner labels `[self-hosted, linux, x64, zack-release]`, Rust 1.100.1. A `plan` job builds only if `apps/desktop`, `package.json`, cargo/toolchain or release scripts changed.
- Test + build Linux, cross-build Windows (`x86_64-pc-windows-gnu`), cross-build and ad-hoc sign macOS, each via `apps/desktop/scripts/package.py package|publish` to Cloudflare R2; updater reads `latest.json`.
- Vars: `ZACK_DEFAULT_URL`, `ZACK_DOWNLOADS_URL`, `ZACK_UPDATE_PUBLIC_KEY`, `ZACK_CARRY_OVER_APP_ID`. Secrets (names only): `R2_ACCOUNT_ID`, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY`, `R2_BUCKET`, `ZACK_UPDATE_PRIVATE_KEY`.
- Current version 0.12.0. If v2 ships a desktop app, keep the app identifier and update key pair and use a higher version, or installed apps will not update. **Do not** publish to the v1 R2 channel by accident: a different repo/bucket prefix until v2 desktop is ready.
- For the 10:00 cutover the web deploy does not need a desktop release, provided the v1 desktop app's API calls are handled (see 4.2).

### 4.4 Cutover order

1. Check B3, B4, Postgres major version. Rehearse §3 on a copy, run verification.
2. Deploy v2 as a second Railway service against the rehearsal DB; health green.
3. Stop v1 (write freeze) → dump → restore into v2 DB → migrate → verify.
4. Move the domain to v2. Keep the v1 service stopped and its DB untouched.
5. Rollback: move the domain back and start v1. Writes made in v2 are lost unless exported.
