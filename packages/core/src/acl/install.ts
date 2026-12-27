import { sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import { everyoneId } from "../db/schema-ours.ts";

/**
 * Hidden projects, enforced by PostgreSQL (row level security). Who may see
 * what is in our own tables (`db/schema-ours.ts`); the rules here are derived
 * and rebuilt at every start.
 *
 * They are not written per table. They follow the foreign keys: a row that
 * refers to a hidden project, task, page, idea ... is hidden too. A new table
 * with such a key is covered at the next start, without an edit here. Only
 * the exceptions are listed.
 */

export const memberRole = "zack_member";

/** Keys that only point at something; the row does not belong to it. */
const pointers = new Set([
  "project.parent_id",
  "doc.parent_id",
  "idea.promoted_project_id",
  "idea.source_id",
  "task.source_id",
  "task.playbook_doc_id",
  "routine.playbook_doc_id",
  "crm_contact.next_task_id",
  "request.recovery_run_id",
]);
const pointerColumns = new Set(["import_id"]);
/** The same as fields of an answer: an id there may be out of sight. */
export const pointerFields = new Set(
  [...pointers].map((at) =>
    at
      .slice(at.indexOf(".") + 1)
      .replace(/_(.)/g, (_, letter: string) => letter.toUpperCase()),
  ),
);

/**
 * Rows made from a text that stays readable where it is: they may outlive a
 * closed project they point at (see `detached`).
 */
const derived = new Set(["doc_link", "meeting_proposal"]);

/** A person's own bookkeeping: reading the subject is enough to write it. */
const personal = new Set([
  "agent_signal",
  "ai_usage",
  "doc_pin",
  "harness_session",
  "inbox_item",
  "relay_message",
  "relay_unread",
  "run_signal_receipt",
  "session_signal",
  "session_subject",
  "session_wake",
  "time_favourite",
  "worker_delivery",
]);

/**
 * Proposals wait for someone else's yes: reading the page is enough to make
 * one. Applying it changes the page, which has rules of its own.
 */
const proposals = new Set(["doc_suggestion"]);

/** References kept as text, "asset:<id>" or "project:<slug>". */
const references = [
  { table: "portfolio_link", column: "from_ref" },
  { table: "portfolio_link", column: "to_ref" },
  { table: "win", column: "of_ref" },
];
/** A chat is kept as text too: "project:<slug>" or "task:<number>". */
const chat = { table: "relay_message", column: "channel", target: "channel" };
/** A card about a page keeps it in its `meta`: the id, older ones the address. */
const card = { table: "inbox_item", column: "meta", target: "page" };
const cardPage = (row = "") =>
  `coalesce(${row}"meta"->>'docId', ${row}"meta"->>'doc')`;
const referenced = ["project", "idea", "asset", "experiment", "task", "doc"];

/**
 * Beside Edit on its page or task: a shared draft is for people, and for an
 * agent only while its person has invited it. The one of the rules for agents
 * is for the workspace owner. For a row of ours_text_draft.
 */
const drafts = "ours_text_draft";
const draftReader = (who: string) =>
  `exists (select 1 from actor a where a.id = ${who} and case when rules_id is not null then a.kind = 'human' and a.role = 'owner' else a.kind = 'human' or
    (a.id = any(help_for) and (help_until ->> a.id::text)::timestamptz > statement_timestamp()) end)`;

/** The rights themselves and our bookkeeping: closed to limited callers. */
const rights = [
  "ours_group",
  "ours_group_member",
  "ours_group_project",
  "ours_agent_set",
  "ours_agent_project",
  "ours_token_limit",
  "ours_deleted_project",
  "ours_prefix_claim",
  "ours_file_ref",
  "ours_chore",
  "ours_chore_agent",
  "ours_chore_pick",
  "ours_chore_access",
  "ours_line",
  "ours_line_agent",
  "ours_line_file",
  "ours_line_work",
  "ours_telegram_link",
  "ours_telegram_code",
];
/** Stands for "some project, nobody knows which" in the history. */
export const unknown = "00000000-0000-0000-0000-000000000000";
/** What a project looks like, not what is in it: only its Admin changes these. */
const settings = new Set([
  "ours_task_field",
  "ours_project_grouping",
  "ours_project_prefix",
]);
/** Columns of a project that daily work moves; all others need Admin. */
const lively =
  "'{status_text,health,status_at,status_by,last_activity_at}'::text[]";

const searched = new Set([
  "comment",
  "doc",
  "doc_entry",
  "source",
  "task",
  "timeline_entry",
]);

type Edge = {
  table: string;
  column: string;
  target: string;
  required?: boolean;
};

function rows<T>(result: unknown): T[] {
  return Array.isArray(result)
    ? (result as T[])
    : ((result as { rows?: T[] })?.rows ?? []);
}

async function graph(db: Db) {
  let keys = rows<Edge>(
    await db.execute(sql`
      select c.relname as "table", a.attname as "column", t.relname as "target", a.attnotnull as "required"
      from pg_constraint k
      join pg_class c on c.oid = k.conrelid
      join pg_class t on t.oid = k.confrelid
      join pg_attribute a on a.attrelid = c.oid and a.attnum = k.conkey[1]
      where k.contype = 'f' and cardinality(k.conkey) = 1
        and c.relnamespace = 'public'::regnamespace
      order by 1, 2`),
  );
  const files = keys.filter(
    (key) => key.target === "file" && !rights.includes(key.table),
  );
  const pointed = new Set(
    keys
      .filter((key) => pointers.has(`${key.table}.${key.column}`))
      .map((key) => key.target),
  );
  keys = keys.filter(
    (key) =>
      key.table !== "event" &&
      !rights.includes(key.table) &&
      !pointers.has(`${key.table}.${key.column}`) &&
      !pointerColumns.has(key.column) &&
      key.table !== key.target,
  );
  const columns = new Set(
    rows<{ at: string }>(
      await db.execute(
        sql`select table_name || '.' || column_name as at from information_schema.columns where table_schema = 'public'`,
      ),
    ).map((row) => row.at),
  );
  // "ref" stands for everything a text reference can name.
  keys.push(
    ...referenced.map((target) => ({ table: "ref", column: target, target })),
    ...references
      .filter((item) => columns.has(`${item.table}.${item.column}`))
      .map((item) => ({ ...item, target: "ref" })),
  );
  if (columns.has(`${chat.table}.${chat.column}`))
    keys.push(
      { table: "channel", column: "project", target: "project" },
      { table: "channel", column: "task", target: "task" },
      chat,
    );
  if (columns.has(`${card.table}.${card.column}`))
    keys.push({ table: "page", column: "doc", target: "doc" }, card);
  // Everything that reaches a project through its keys, parents first.
  const edges = new Map<string, Edge[]>([["project", []]]);
  const guarded = new Set(["project"]);
  for (let size = 0; size !== guarded.size; ) {
    size = guarded.size;
    for (const key of keys) if (guarded.has(key.target)) guarded.add(key.table);
  }
  const open = new Set(guarded);
  open.delete("project");
  while (open.size) {
    const next = [...open].filter((table) =>
      keys.every(
        (key) =>
          key.table !== table ||
          !guarded.has(key.target) ||
          edges.has(key.target),
      ),
    );
    if (!next.length)
      throw new Error(`Access rules: circular keys in ${[...open].join(", ")}`);
    for (const table of next) {
      edges.set(
        table,
        keys.filter((key) => key.table === table && guarded.has(key.target)),
      );
      open.delete(table);
    }
  }
  edges.delete("ref");
  edges.delete("channel");
  edges.delete("page");
  return { edges, files, pointed };
}

const base = [
  `create schema if not exists acl_read`,
  `create schema if not exists acl`,
  `alter table public.event add column if not exists acl_refs uuid[]`,
  `alter table public.event add column if not exists acl_projects uuid[]`,
  `create index if not exists event_acl_refs on public.event using gin (acl_refs)`,

  // Every project, deleted ones too, with itself (depth 0) and its parents.
  `create or replace function acl.chain() returns table (project_id uuid, at uuid, depth int)
   language sql stable security definer set search_path = public, pg_temp as $$
     with recursive known as (
       select id, parent_id from project
       union all select id, parent_id from ours_deleted_project d where not exists (select 1 from project p where p.id = d.id)
     ), chain as (
       select id, id as at, parent_id as up, 0 as depth from known
       union all select c.id, k.id, k.parent_id, c.depth + 1 from chain c join known k on k.id = c.up where c.depth < 10
     ) select id, at, depth from chain $$`,
  // What Everyone has where nothing is set: none. The author's own tests
  // replace this one function (db/testing.ts), because they expect open projects.
  `create or replace function acl.standard() returns int language sql immutable as $$ select 0 $$`,
  // Which project's settings count: the nearest with any, its own first, else
  // its parent's. Everyone is a group like the others here (schema-ours.ts).
  `create or replace function acl.ruled() returns table (project_id uuid, at uuid)
   language sql stable security definer set search_path = public, pg_temp as $$
     select distinct on (c.project_id) c.project_id, c.at from acl.chain() c
     where exists (select 1 from ours_group_project r where r.project_id = c.at)
     order by c.project_id, c.depth $$`,
  // 0 hidden, 1 view, 2 edit, 3 admin, for every project, deleted ones too. The
  // highest of a person's groups and Everyone. The workspace owner has admin
  // everywhere, and so has the owner's agent without projects of its own; no
  // other agent gets more than edit. Somebody unknown has what Everyone has.
  `create or replace function acl.levels(who uuid)
   returns table (project_id uuid, level int) language sql stable security definer set search_path = public, pg_temp as $$
     with me as (
       select p.id person, p.role = 'owner' and p.kind = 'human' boss, a.kind = 'agent' agent
       from actor a join actor p on p.id = coalesce(case when a.kind = 'agent' then a.owner_id end, a.id)
       where a.id = who
     ), chain as materialized (select * from acl.chain()
     ), given as (
       select r.project_id as at, max(array_position('{view,edit,admin}'::text[], r.level)) as level from ours_group_project r
       where r.group_id = '${everyoneId}' or r.group_id in (select group_id from ours_group_member where actor_id = (select person from me))
       group by 1
     ), ruled as (
       select distinct on (c.project_id) c.project_id, c.at from chain c
       where c.at in (select r.project_id from ours_group_project r) order by c.project_id, c.depth
     ), own as (
       select distinct on (c.project_id) c.project_id as id, r.level from chain c
       join ours_agent_project r on r.project_id = c.at and r.agent_id = who
       order by c.project_id, c.depth
     )
     select k.project_id, least(
       case when (select boss from me) then 3 when r.at is null then acl.standard() else coalesce(g.level, 0) end,
       case when exists (select 1 from ours_agent_set where agent_id = who) then coalesce(case o.level when 'edit' then 2 when 'view' then 1 end, 0)
            when (select agent and not boss from me) then greatest(2, acl.standard()) else 3 end)
     from chain k left join ruled r on r.project_id = k.project_id left join given g on g.at = r.at left join own o on o.id = k.project_id
     where k.depth = 0 $$`,
  // Closed: Everyone has nothing there.
  `create or replace function acl.closed() returns setof uuid language sql stable security definer set search_path = public, pg_temp as $$
     select project_id from acl.levels('${unknown}') where level = 0 $$`,

  // Whether an agent has projects of its own; without, it has its person's.
  `create or replace function acl.own_set(who uuid) returns boolean language sql stable security definer set search_path = public, pg_temp as $$
     select exists (select 1 from ours_agent_set where agent_id = who) $$`,

  // Before anything changes who may see what, the state so far is kept for the
  // rest of the transaction: rights.ts compares it once the operation is done.
  `create or replace function acl.rights() returns text[] language sql stable security definer set search_path = public, pg_temp as $$
     select coalesce(array_agg(x), '{}') from (
       select 'closed:' || x as x from acl.closed() x
       union all select a.id || ':' || l.project_id || ':' || l.level from actor a cross join lateral acl.levels(a.id) l
         where l.level < 3 and (a.kind = 'human' or acl.own_set(a.id))) y $$`,
  `create or replace function acl.keep_rights() returns trigger language plpgsql security definer set search_path = public, pg_temp as $$ begin
     if coalesce(current_setting('zack.rights', true), '') = '' then
       perform set_config('zack.rights', acl.rights()::text, true);
     end if;
     return null; end $$`,
  ...[
    ["project", "update of parent_id or delete"],
    ["ours_group", "delete"],
    ["ours_group_member", "insert or delete"],
    ["ours_group_project", "insert or update or delete"],
    ["ours_agent_set", "insert or delete"],
    ["ours_agent_project", "insert or update or delete"],
  ].flatMap(([table, events]) => [
    `drop trigger if exists acl_rights on public.${table}`,
    `create trigger acl_rights before ${events} on public.${table} for each statement execute function acl.keep_rights()`,
  ]),

  // Whether nothing at all is closed to this caller: the workspace owner, and
  // the owner's agents without projects of their own. Everybody else is
  // limited, also who has every project: only the owner creates one.
  `create or replace function acl.free(who uuid) returns boolean language sql stable security definer set search_path = public, pg_temp as $$
     select not acl.own_set(who) and case when exists (
         select 1 from actor a join actor p on p.id = coalesce(case when a.kind = 'agent' then a.owner_id end, a.id)
         where a.id = who and p.role = 'owner' and p.kind = 'human') then true
       else acl.standard() = 3 and not exists (select 1 from acl.levels(who) where level < 3) end $$`,
  // Runs with the full role, once per operation. False: this caller keeps the
  // full role. A read also notes the projects there are (zack.known): one made
  // while it runs is out of its sight. A write holds the lock of all writes.
  `create or replace function acl.enter(who uuid, reading boolean default false) returns boolean
   language plpgsql security definer set search_path = public, pg_temp as $$
   declare hidden uuid[] := '{}'; locked uuid[] := '{}'; fixed uuid[] := '{}'; known uuid[]; own boolean := acl.own_set(who); free boolean := acl.free(who);
   begin
     if not free then
       select coalesce(array_agg(project_id) filter (where level = 0), '{}'), coalesce(array_agg(project_id) filter (where level < 2), '{}'),
           coalesce(array_agg(project_id) filter (where level < 3), '{}'), array_agg(project_id)
         into hidden, locked, fixed, known from acl.levels(who);
       -- Old history that no longer says which project it was about: only for
       -- those from whom nothing is hidden.
       if own or cardinality(hidden) > 0 then
         hidden := hidden || '${unknown}'::uuid; locked := locked || '${unknown}'::uuid; fixed := fixed || '${unknown}'::uuid;
       end if;
     end if;
     perform set_config('zack.actor', who::text, true), set_config('zack.hidden', hidden::text, true),
       set_config('zack.locked', locked::text, true), set_config('zack.fixed', fixed::text, true),
       set_config('zack.known', case when reading and not free then coalesce(known, '{}')::text else '' end, true),
       set_config('zack.outside', (not own)::text, true), set_config('zack.free', free::text, true);
     return not free;
   end $$`,
  // A deleted project may come back to its place through whoever had Admin.
  `create or replace function acl.returns(project uuid, parent uuid) returns boolean language sql stable security definer set search_path = public, pg_temp as $$
     select exists (select 1 from ours_deleted_project where id = project and parent_id is not distinct from parent)
       and exists (select 1 from acl.levels(current_setting('zack.actor')::uuid) where project_id = project and level = 3) $$`,

  // For what the server sends or reads on its own (recipients.ts).
  `create or replace function acl.hides(who uuid) returns boolean language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
     return exists (select 1 from acl.levels(who) where level = 0); end $$`,
  `create or replace function acl.locked_for(who uuid) returns setof uuid language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
     return query select project_id from acl.levels(who) where level < 2; end $$`,
  `create or replace function acl.may(who uuid, kind text, ref text, below int) returns boolean language plpgsql volatile security definer set search_path = public, pg_temp as $$
   declare names constant text[] := '{zack.actor,zack.hidden,zack.locked,zack.fixed,zack.known,zack.outside,zack.free}'; kept text[]; answer boolean;
   begin
     kept := array(select coalesce(current_setting(n, true), '') from unnest(names) with ordinality x(n, i) order by i);
     perform acl.enter(who);
     execute format('select not exists (select 1 from acl.%I($2) x where x::text = $1)', 'below_' || kind) into answer using ref, below;
     perform set_config(names[i], kept[i], true) from generate_subscripts(names, 1) i;
     return answer; end $$`,
  // Which of these rows this person or agent cannot read.
  `create or replace function acl.out_of_sight(who uuid, kind text, among text[]) returns text[] language plpgsql volatile security definer set search_path = public, pg_temp as $$
   declare names constant text[] := '{zack.actor,zack.hidden,zack.locked,zack.fixed,zack.known,zack.outside,zack.free}'; kept text[]; answer text[];
   begin
     kept := array(select coalesce(current_setting(n, true), '') from unnest(names) with ordinality x(n, i) order by i);
     perform acl.enter(who);
     execute format('select array(select x::text from acl.%I(1) x where x::text = any($1))', 'below_' || kind) into answer using among;
     perform set_config(names[i], kept[i], true) from generate_subscripts(names, 1) i;
     return answer; end $$`,

  // A digest keeps its lines as text. "ref" is a page's or project's address.
  // One that nobody has any more says nothing about who may read the line.
  `create or replace function acl.readable_lines(lines jsonb) returns jsonb language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
     if coalesce(current_setting('zack.hidden', true), '') in ('', '{}') or lines is null then return lines; end if;
     return (select coalesce(jsonb_agg(l order by i), '[]') from jsonb_array_elements(lines) with ordinality x(l, i)
       where case when l->>'kind' in ('more', 'task_duplicates') then true when l->>'kind' = 'dormant_project'
         then exists (select 1 from project where slug = l->>'ref' and id not in (select acl.below_project(1)))
         else exists (select 1 from doc where (slug = l->>'ref' or aliases @> array[l->>'ref']) and id not in (select acl.below_doc(1))) end); end $$`,
  `create or replace function acl.readable_summary(summary text, lines jsonb) returns text language plpgsql stable security definer set search_path = public, pg_temp as $$
   declare open jsonb := acl.readable_lines(lines); begin
     if open is not distinct from lines then return summary; end if;
     return (select coalesce(string_agg('• ' || (l->>'label'), e'\n' order by i), '') from jsonb_array_elements(open) with ordinality x(l, i)); end $$`,

  // A deleted project keeps its place, so its rules still hold for its history.
  `create or replace function acl.project_deleted() returns trigger language plpgsql security definer set search_path = public, pg_temp as $$ begin
     insert into ours_deleted_project (id, parent_id) values (old.id, old.parent_id)
       on conflict (id) do update set parent_id = excluded.parent_id;
     return null; end $$`,
  `drop trigger if exists acl_deleted on public.project`,
  `create trigger acl_deleted after delete on public.project for each row execute function acl.project_deleted()`,

  // Which rows embed a file as /api/v1/files/<id>, in any column.
  `create or replace function acl.files_in(content text) returns setof uuid language sql stable security definer set search_path = public, pg_temp as $$
     select f.id from file f where f.id in (
       select m[1]::uuid from regexp_matches(content, '/files/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})', 'gi') m) $$`,
  `create or replace function acl.file_refs() returns trigger language plpgsql security definer set search_path = public, pg_temp as $$ begin
     if tg_op <> 'INSERT' and old::text like '%/files/%' then
       delete from ours_file_ref where source = tg_table_name and row_id = old.id;
     end if;
     if tg_op <> 'DELETE' and new::text like '%/files/%' then
       insert into ours_file_ref select id, tg_table_name, new.id from acl.files_in(new::text) id on conflict do nothing;
     end if;
     return null; end $$`,

  // No setting means no answer: a query outside an operation fails.
  `create or replace function acl.projects(below int) returns uuid[] language plpgsql stable security definer set search_path = public, pg_temp as $$
   declare listed uuid[] := current_setting(case below when 1 then 'zack.hidden' when 2 then 'zack.locked' else 'zack.fixed' end)::uuid[]; begin
     if coalesce(current_setting('zack.known', true), '') = '' then return listed; end if;
     return listed || array(select id from project where id not in (select unnest(current_setting('zack.known')::uuid[]))); end $$`,
  `create or replace function acl.outside() returns boolean language sql stable as $$
     select current_setting('zack.outside')::boolean $$`,
  `create or replace function acl.below_project(below int) returns setof uuid language sql stable as $$
     select unnest(acl.projects(below)) $$`,
];

// Without this mark PostgreSQL may not use a text index under a policy: it
// cannot rule out that the function tells about hidden rows in an error.
// Nobody but Zack's own code sends SQL here.
const leakproof = [
  "to_tsvector(regconfig, text)",
  "ts_match_vq(tsvector, tsquery)",
  "ts_match_qv(tsquery, tsvector)",
  "textlike(text, text)",
  "textcat(text, text)",
  "lower(text)",
  '"left"(text, integer)',
  "octet_length(text)",
  "int4pl(integer, integer)",
  "enum_eq(anyenum, anyenum)",
  "arraycontains(anyarray, anyarray)",
  "arrayoverlap(anyarray, anyarray)",
  "texticlike(text, text)",
  "array_to_string(anyarray, text)",
  "similarity_op(text, text)",
  "word_similarity_op(text, text)",
  "word_similarity_commutator_op(text, text)",
];

/** The server's own message at a failed start leaves the reason out. */
function refuse(reason: string): never {
  console.error(reason);
  throw new Error(reason);
}

/** The role and the marks, which need more than an ordinary login may do. */
async function prepare(db: Db) {
  const state = async () => {
    const [row] = rows<{ login: string; role: boolean; marks: string[] }>(
      await db.execute(sql`select current_user as login,
        exists (select 1 from pg_roles where rolname = ${memberRole}) as role,
        array(select name from unnest(array[${sql.join(
          leakproof.map((name) => sql`${name}`),
          sql`, `,
        )}]::text[]) name
          join pg_proc on oid = to_regprocedure(name) where not proleakproof) as marks`),
    );
    return row;
  };
  const before = await state();
  const needed = [
    ...(before.role ? [] : [`create role ${memberRole} nologin`]),
    `grant ${memberRole} to ${q(before.login)}`,
    ...before.marks.map((name) => `alter function ${name} leakproof`),
  ];
  const denied: string[] = [];
  for (const statement of needed) {
    if (statement.startsWith("grant") && (await maySwitch(db))) continue;
    // One that already exists: another database of this server just made it.
    const [row] = rows<{ failed: string }>(
      await db.transaction(async (tx) => {
        await tx.execute(
          sql.raw(`do $do$ begin
            ${statement};
            perform set_config('zack.failed', '', true);
          exception when duplicate_object or unique_violation then perform set_config('zack.failed', '', true);
            when insufficient_privilege or undefined_object then perform set_config('zack.failed', sqlerrm, true);
          end $do$`),
        );
        return tx.execute(sql`select current_setting('zack.failed') as failed`);
      }),
    );
    if (row.failed) denied.push(statement);
  }
  if (denied.length)
    refuse(
      `Hidden projects cannot be set up: the database login "${before.login}" may not run the statements below. Run them once as a superuser in this database, or give Zack a superuser login. To start without hidden projects, set ZACK_ACL=off.\n${denied.join(";\n")};`,
    );
}
async function maySwitch(db: Db) {
  const [row] = rows<{ may: boolean }>(
    await db.execute(
      sql`select coalesce((select pg_has_role(current_user, oid, 'SET') from pg_roles where rolname = ${memberRole}), false) as may`,
    ),
  );
  return row.may;
}

/** The column other tables refer to, with its type: "id" almost everywhere. */
async function identities(db: Db) {
  return new Map(
    rows<{ table: string; column: string; type: string }>(
      await db.execute(sql`
        select c.relname as "table", a.attname as "column", format_type(a.atttypid, null) as "type"
        from pg_index i join pg_class c on c.oid = i.indrelid
        join pg_attribute a on a.attrelid = c.oid and a.attnum = i.indkey[0]
        where i.indisprimary and i.indnkeyatts = 1 and c.relnamespace = 'public'::regnamespace`),
    ).map((row) => [row.table, row]),
  );
}

const q = (name: string) => `"${name}"`;
/** What a row holds of the thing it belongs to. */
const held = (key: Edge, row = "") =>
  key.target === card.target ? cardPage(row) : `${row}${q(key.column)}`;

/** The emergency exit: ZACK_ACL=off starts without any rule. */
const off = () => process.env.ZACK_ACL === "off";

/** Builds the rules, all or nothing. Run after the migrations. */
export async function installAcl(db: Db) {
  if (off()) return;
  await prepare(db);
  await db.transaction((tx) => build(tx));
}

/** Every domain write takes it (db/index.ts): another server may be live. */
const writeLock = sql`select pg_advisory_xact_lock(60217002)`;

async function build(db: Db) {
  await db.execute(writeLock);
  for (const statement of base) await db.execute(sql.raw(statement));
  const { edges, files, pointed } = await graph(db);
  const ids = await identities(db);
  const statements: string[] = [
    `create or replace function acl.below_ref(below int) returns setof text language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
       if cardinality(acl.projects(below)) = 0 then return; end if;
       return query select 'project:' || slug from project where id in (select acl.below_project(below))
       ${referenced.map((table) => `union all select '${table}:' || x from acl.below_${table}(below) x`).join(" ")};
     end $$`,
    // Nobody can open the chat of a task or project that is gone, so it stays
    // out of sight of those from whom something is hidden.
    `create or replace function acl.below_channel(below int) returns setof text language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
       if cardinality(acl.projects(below)) = 0 then return; end if;
       return query select 'project:' || slug from project where id in (select acl.below_project(below))
         union all select 'task:' || num from task where id in (select acl.below_task(below))
         union all select distinct m.channel from relay_message m where (m.channel like 'task:%' and not exists (select 1 from task t where 'task:' || t.num = m.channel))
           or (m.channel like 'project:%' and not exists (select 1 from project p where 'project:' || p.slug = m.channel));
     end $$`,
  ];
  // A card's page by id and by address. One that is gone counts as hidden. Two
  // questions, not one with "or": that would compare each card with each page.
  if (edges.has(card.table))
    statements.push(
      `create or replace function acl.below_page(below int) returns setof text language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
         if cardinality(acl.projects(below)) = 0 then return; end if;
         return query select unnest(array[id::text, slug]) from doc where id in (select acl.below_doc(below))
           union all select ${cardPage("i.")} from inbox_item i where ${cardPage("i.")} is not null
             and not exists (select 1 from doc d where ${cardPage("i.")} = d.id::text)
             and not exists (select 1 from doc d where ${cardPage("i.")} = d.slug);
       end $$`,
    );
  for (const [table, keys] of edges) {
    if (table === "project") continue;
    const noProject = keys.map((key) => `${held(key)} is null`).join(" and ");
    // plpgsql keeps its plans, and nothing hidden costs one comparison.
    const id = ids.get(table);
    if (id)
      statements.push(
        `create or replace function acl.below_${table}(below int) returns setof ${id.type}
         language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
           if cardinality(acl.projects(below)) = 0 and (below = 1 or acl.outside()) then return; end if;
           return query select ${q(id.column)} from public.${q(table)} where ${keys
             .map(
               (key) =>
                 `${held(key)} in (select acl.below_${key.target}(below))`,
             )
             .join(
               " or ",
             )} or (below > 1 and not acl.outside() and ${noProject});
         end $$`,
      );
  }
  const check = (keys: Edge[], below: 1 | 2 | 3, row = "") =>
    keys
      .map(
        (key) =>
          `(${held(key, row)} is null or ${held(key, row)} not in (select acl.below_${key.target}(${below})))`,
      )
      .join(" and ");
  // A link in a page is the page's own: where it leads need only be readable.
  const changeable = (table: string, keys: Edge[], row = "") => {
    if (table !== "doc_link")
      return check(keys, settings.has(table) ? 3 : 2, row);
    const page = keys.filter((key) => key.column === "from_doc_id");
    return `${check(page, 2, row)} and ${check(keys, 1, row)}`;
  };
  // Even reading a shared draft requires Edit on the current target.
  const draftVisible = `${check(edges.get(drafts) ?? [], 2)} and ${draftReader("current_setting('zack.actor')::uuid")}`;
  for (const [table, own] of edges) {
    const keys =
      table === "project" ? [{ table, column: "id", target: "project" }] : own;
    const visible = table === drafts ? draftVisible : check(keys, 1);
    const inside = `((select acl.outside()) or not (${keys.map((key) => `${held(key)} is null`).join(" and ")}))`;
    const readable = personal.has(table) || proposals.has(table);
    // A new project is not in the list yet: its parent decides. Without one it
    // is for the workspace owner.
    const editable =
      readable || table === drafts
        ? visible
        : table === "project"
          ? `current_setting('zack.free')::boolean or (parent_id is not null and parent_id not in (select acl.below_project(3))) or acl.returns(id, parent_id)`
          : `${changeable(table, keys)} and ${inside}`;
    // What of a project may change, its trigger says.
    const updatable = table === "project" ? check(keys, 2) : editable;
    const full = `public.${q(table)}`;
    for (const command of ["select", "insert", "update", "delete"]) {
      const name = `acl_${command}`;
      statements.push(`drop policy if exists ${name} on ${full}`);
      statements.push(
        `create policy ${name} on ${full} for ${command} to ${memberRole} ${
          command === "insert"
            ? `with check (${editable})`
            : command === "update"
              ? `using (${visible}) with check (${updatable})`
              : `using (${visible})`
        }`,
      );
    }
    statements.push(`alter table ${full} enable row level security`);
    // Under a policy PostgreSQL never uses an index on coalesce(...), which
    // the search indexes have. A plain view with the same condition may. The
    // searching operations find these first in their search_path (identity.ts).
    if (searched.has(table))
      statements.push(
        `create or replace view acl_read.${q(table)} as select * from ${full} where ${visible}`,
      );
    statements.push(`drop trigger if exists acl_locked on ${full}`);
    if (!readable) {
      // The policy sees only the new row of an update and skips a delete
      // silently: this refuses both by the old row.
      statements.push(
        `create or replace function acl.locked_${table}() returns trigger language plpgsql as $$ begin
           if cardinality(acl.projects(${settings.has(table) ? 3 : 2})) > 0 and not (${changeable(table, keys, "old.")}) then
             raise insufficient_privilege using message = 'acl: ${settings.has(table) ? "admin" : "edit"}';
           end if;${
             table === "project"
               ? `
           if (tg_op = 'DELETE' or to_jsonb(new) - ${lively} - case when new.dormant_at is null then 'dormant_at' else '' end
               is distinct from to_jsonb(old) - ${lively} - case when new.dormant_at is null then 'dormant_at' else '' end)
             and (old.id in (select acl.below_project(3)) or tg_op = 'UPDATE' and new.parent_id is distinct from old.parent_id and new.parent_id in (select acl.below_project(3))) then
             raise insufficient_privilege using message = 'acl: admin';
           end if;`
               : ""
           }
           return case tg_op when 'DELETE' then old else new end;
         end $$`,
        `create trigger acl_locked before update or delete on ${full} for each row when (current_user = '${memberRole}') execute function acl.locked_${table}()`,
      );
    }
  }

  statements.push(...addresses(edges), ...naming(edges, ids));
  // An old import batch names the pages of what it held back. Two questions
  // here too: with "or" neither index is used.
  if (edges.has("memory_import"))
    statements.push(
      `create or replace function acl.names_hidden_page(sidecar jsonb) returns boolean language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
         if sidecar = '[]' then return false; end if;
         return exists (select 1 from jsonb_array_elements(sidecar) x join doc d on d.slug = x->>'doc' where d.id in (select acl.below_doc(1))
           union all select 1 from doc where aliases && array(select x->>'doc' from jsonb_array_elements(sidecar) x) and id in (select acl.below_doc(1))); end $$`,
      `drop policy if exists acl_sidecar on public.memory_import`,
      `create policy acl_sidecar on public.memory_import as restrictive to ${memberRole} using (not acl.names_hidden_page(sidecar))`,
    );
  statements.push(...detaching(edges, ids));
  statements.push(
    // Which of these ids, found in an answer, are out of the caller's sight.
    `create or replace function acl.concealed(found uuid[]) returns setof uuid language sql stable security definer set search_path = public, pg_temp as $$
       ${[...pointed]
         .filter((table) => edges.has(table) && ids.get(table)?.type === "uuid")
         .map(
           (table) =>
             `select x from acl.below_${table}(1) x where x = any(found)`,
         )
         .join(" union ")} $$`,
  );

  // History: one event can touch several rows. It carries the projects they
  // belong to; a move adds the new project to the row's earlier events.
  const kinds = [...edges].filter(([table]) => table !== "project");
  const parents = [];
  for (const [table, keys] of kinds)
    for (const key of keys.filter((key) => key.target !== "ref"))
      if (
        ids.get(table)?.type === "uuid" &&
        ids.get(key.target)?.type === "uuid"
      )
        parents.push(
          `select ${q(key.column)} from public.${q(table)} where id = any(found)`,
        );
  // An entry about a card holds the whole card, so the trigger finds the page
  // there. The card itself is asked only when somebody's view is limited.
  if (edges.has(card.table))
    parents.push(
      `select d.id from inbox_item i join doc d on ${cardPage("i.")} in (d.id::text, d.slug) where i.id = any(found)`,
    );
  statements.push(
    `create or replace function acl.event_refs() returns trigger language plpgsql security definer set search_path = public, pg_temp as $$
     declare found uuid[]; size int := -1; uuids constant text := '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$';
     begin
       select array_agg(distinct value::uuid) into found from (
         select new.entity_id::text as value
         union all select item->>'id' from jsonb_array_elements(new.changes) item
         union all select coalesce(side->'meta'->>'docId', case item->>'entity' when '${card.table}' then (select id::text from doc where slug = side->'meta'->>'doc') end) from jsonb_array_elements(new.changes) item
           cross join lateral (values (item->'before'), (item->'after')) sides(side)
         union all select coalesce((select id::text from project where 'project:' || slug = v.value), substring(v.value from '^[a-z]+:([0-9a-f-]{36})$'), v.value) from jsonb_array_elements(new.changes) item
           cross join lateral (select item->'before' as side union all select item->'after') sides
           cross join lateral jsonb_each_text(case jsonb_typeof(side) when 'object' then side else '{}' end) v
           where not (v.key = 'parentId' and item->>'entity' = 'project') and v.key in ('projectId','taskId','docId','ideaId','experimentId','sourceId','requestId','runId','meetingId','seriesId','assetId','contactId','routineId','commentId','fromId','toId','targetDocId','targetProjectId','targetTaskId','mergeDocId','timeEntryId','fieldId','parentId','of','from','to')
         union all select n::text from jsonb_array_elements(new.changes) item
           cross join lateral (select item->'before' as side union all select item->'after') sides
           cross join lateral acl.named(item->>'entity', side) n where n <> '${unknown}'
       ) x where value ~ uuids;
       while cardinality(found) <> size loop
         size := cardinality(found);
         select array_agg(distinct r) into found from (select unnest(found) r union all ${parents.join(" union all ")}) y where r is not null;
       end loop;
       new.acl_refs := found;
       -- An update stamps an old entry again; one marked as unknown stays so
       -- unless it names a project after all.
       select coalesce(array_agg(id), case tg_op when 'UPDATE' then new.acl_projects end, '{}') into new.acl_projects
         from (select id from project union select id from ours_deleted_project) p where id = any(found);
       -- Undoing such an entry shows the same rows.
       if not new.acl_projects @> '{${unknown}}' and (acl.names_gone(new.changes)
         or tg_op = 'INSERT' and exists (select 1 from event where id = new.reverts_id and acl_projects @> '{${unknown}}')) then
         new.acl_projects := new.acl_projects || '${unknown}'::uuid;
       end if;
       return new;
     end $$`,
    `drop trigger if exists acl_refs on public.event`,
    `create trigger acl_refs before insert or update of acl_refs on public.event for each row execute function acl.event_refs()`,
    `create or replace function acl.moved() returns trigger language plpgsql security definer set search_path = public, pg_temp as $$ begin
       update event set acl_projects = acl_projects || new.project_id where acl_refs @> array[new.id] and not acl_projects @> array[new.project_id];
       return null; end $$`,
    // History from before these rules: the trigger stamps it. Where the
    // subject is gone and names no project, only those from whom nothing is
    // hidden read on.
    `update public.event set acl_projects = '{${unknown}}' where acl_projects is null and entity_id not in (${[
      ...ids.values(),
    ]
      .filter((id) => id.type === "uuid" && id.column === "id")
      .map((id) => `select id from public.${q(id.table)}`)
      .join(" union all ")})`,
    `update public.event set acl_refs = null where acl_refs is null`,
    `alter table public.event enable row level security`,
    ...["select", "update", "delete"].flatMap((command) => [
      `drop policy if exists acl_${command} on public.event`,
      `create policy acl_${command} on public.event for ${command} to ${memberRole} using (not acl_projects && (select acl.projects(1)))`,
    ]),
    `drop policy if exists acl_insert on public.event`,
    `create policy acl_insert on public.event for insert to ${memberRole} with check (true)`,
  );
  for (const [table, keys] of kinds)
    if (keys.some((key) => key.column === "project_id"))
      statements.push(
        `drop trigger if exists acl_moved on public.${q(table)}`,
        `create trigger acl_moved after update of project_id on public.${q(table)} for each row when (new.project_id is not null and new.project_id is distinct from old.project_id) execute function acl.moved()`,
      );

  statements.push(...opening(edges, ids));

  // A file belongs to the rows that refer to it or embed its address.
  const embedding = [...edges.keys()].filter((table) => {
    const id = ids.get(table);
    return id?.type === "uuid" && id.column === "id";
  });
  statements.push(`delete from public.ours_file_ref`);
  for (const table of embedding)
    statements.push(
      `drop trigger if exists acl_files on public.${q(table)}`,
      `create trigger acl_files after insert or update or delete on public.${q(table)} for each row execute function acl.file_refs()`,
      `insert into public.ours_file_ref select f, '${table}', t.id from public.${q(table)} t, acl.files_in(t::text) f where t::text like '%/files/%' on conflict do nothing`,
    );
  const referring = files.map(
    ({ table, column }) =>
      `or exists (select 1 from public.${q(table)} where ${q(column)} = file${
        embedding.includes(table)
          ? ` and id not in (select acl.below_${table}(1))`
          : ""
      })`,
  );
  statements.push(
    // Live updates carry only an id: the newest history entry about it decides.
    `create or replace function acl.event_open(subject uuid) returns boolean language sql stable security definer set search_path = public, pg_temp as $$
       select coalesce((select not acl_projects && acl.projects(1) from event where entity_id = subject order by created_at desc, id limit 1), true) $$`,
    // The published rules for agents are for everyone, and so is a file in them.
    `create or replace function acl.file_in_rules(file uuid) returns boolean
     language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
       return exists (select 1 from ours_agent_rules where text ilike '%/files/' || file || '%'); end $$`,
    // In a shared draft and nowhere else: whoever sees everything published
    // does not see this one for that.
    `create or replace function acl.file_only_drafted(file uuid) returns boolean
     language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
       return exists (select 1 from ours_file_ref r where r.file_id = file and r.source = '${drafts}')
         and not exists (select 1 from ours_file_ref r where r.file_id = file and r.source <> '${drafts}')
         and not (acl.file_in_rules(file) ${files.map(({ table, column }) => `or exists (select 1 from public.${q(table)} where ${q(column)} = file)`).join(" ")});
     end $$`,
    // For callers without a limited role, who pass by every rule here
    // (files.ts): the owner's own agent needs an invitation too.
    `create or replace function acl.file_draft_closed(file uuid, who uuid) returns boolean
     language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
       return acl.file_only_drafted(file)
         and not exists (select 1 from ours_file_ref r join ${drafts} d on d.id = r.row_id
           where r.file_id = file and r.source = '${drafts}' and ${draftReader("who")});
     end $$`,
    `create or replace function acl.file_visible(file uuid, author uuid) returns boolean
     language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
       return (cardinality(acl.projects(1)) = 0 and not acl.file_only_drafted(file))
         or author = current_setting('zack.actor')::uuid
         or acl.file_in_rules(file)
         ${referring.join(" ")}
         or exists (select 1 from ours_file_ref r where r.file_id = file and case r.source ${embedding
           .map((table) =>
             table === drafts
               ? `when '${table}' then exists (select 1 from ${table} d where d.id = r.row_id and ${draftVisible})`
               : `when '${table}' then r.row_id not in (select acl.below_${table}(1))`,
           )
           .join(" ")} end);
     end $$`,
    // Used by a row that this caller cannot see (files.ts).
    `create or replace function acl.file_used(file uuid) returns boolean
     language plpgsql stable security definer set search_path = public, pg_temp as $$ begin
       if coalesce(current_setting('zack.actor', true), '') <> '' and exists (select 1 from ours_file_ref r join ${drafts} d on d.id = r.row_id
         where r.file_id = file and r.source = '${drafts}' and not (${draftVisible})) then return true; end if;
       if coalesce(current_setting('zack.hidden', true), '') in ('', '{}') then return false; end if;
       return exists (select 1 from ours_file_ref r where r.file_id = file and case r.source ${embedding
         .map(
           (table) =>
             `when '${table}' then r.row_id in (select acl.below_${table}(1))`,
         )
         .join(" ")} end)
       ${files
         .filter(({ table }) => embedding.includes(table))
         .map(
           ({ table, column }) =>
             `or exists (select 1 from public.${q(table)} where ${q(column)} = file and id in (select acl.below_${table}(1)))`,
         )
         .join(" ")};
     end $$`,
    `alter table public.file enable row level security`,
    `drop policy if exists acl_all on public.file`,
    `create policy acl_all on public.file to ${memberRole} using (acl.file_visible(id, created_by)) with check (true)`,

    `grant usage on schema public, acl, acl_read to ${memberRole}`,
    `grant select on all tables in schema acl_read to ${memberRole}`,
    `grant select, insert, update, delete on all tables in schema public to ${memberRole}`,
    `grant usage, select, update on all sequences in schema public to ${memberRole}`,
    `revoke all on ${rights.map((table) => `public.${table}`).join(", ")} from ${memberRole}`,
    `revoke all on function acl.levels(uuid), acl.enter(uuid, boolean) from public`,
  );
  for (const statement of statements)
    try {
      await db.execute(sql.raw(statement));
    } catch (error) {
      throw new Error(`Access rules failed at: ${statement.slice(0, 1500)}`, {
        cause: error,
      });
    }
}

/**
 * Rows that name a record inside a JSON column, where no key says so: the
 * columns to look into, by table. Such a row, and its history, is hidden from
 * everyone who may not see all it names. What names a record that is gone is
 * hidden from those from whom something is hidden: nobody can tell any more.
 * test/hidden-projects/stored-json.test.ts asks for a decision on each new one.
 */
const naming = (
  edges: Map<string, Edge[]>,
  ids: Awaited<ReturnType<typeof identities>>,
) => {
  const inside: Record<string, string[]> = {
    meeting_proposal: ["payload"],
    portfolio_suggestion: ["input", "base"],
    inbox_item: ["meta"],
  };
  const row = (columns: string[]) =>
    `jsonb_build_object(${columns.map((name) => `'${name}', ${name}`).join(", ")})`;
  const known = ["task", "routine", "asset", "win", "idea"].filter((table) =>
    edges.has(table),
  );
  const idIn = (text: string) =>
    `substring(${text} from '([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$')::uuid`;
  const there = [
    "ours_deleted_project",
    ...[...edges.keys()].filter((table) => {
      const id = ids.get(table);
      return id?.type === "uuid" && id.column === "id";
    }),
  ];
  return [
    // What a row of this table names: "project:<address>", or a text that ends
    // in an id. An inbox card lists the tasks and routines of someone switched
    // off, or tells of a change by its event.
    `create or replace function acl.names(kind text, x jsonb) returns setof text language sql stable security definer set search_path = public, pg_temp as $$
       select case when v.key = 'project' then 'project:' || regexp_replace(v.value, '^project:', '') else v.value end
         from jsonb_path_query(case kind ${Object.entries(inside)
           .map(
             ([table, columns]) =>
               `when '${table}' then ${
                 table === "inbox_item"
                   ? "jsonb_build_array(x->'meta'->'tasks', x->'meta'->'routines')"
                   : `jsonb_build_array(${columns.map((name) => `x->'${name}'`).join(", ")})`
               }`,
           )
           .join(" ")} end, 'strict $.**') o
         cross join lateral jsonb_each_text(case jsonb_typeof(o) when 'object' then o else '{}' end) v
         where v.key in ('id', 'taskId', 'projectId', 'project', 'contactId', 'assetId', 'of') and v.value is not null $$`,
    `create or replace function acl.named(kind text, x jsonb) returns setof uuid language sql stable security definer set search_path = public, pg_temp as $$
       select coalesce(case when said like 'project:%' then (select id from project where slug = substr(said, 9)) else ${idIn("said")} end, '${unknown}') from acl.names(kind, x) said
       union all select unnest(acl_projects) from event
         where kind = 'inbox_item' and id = (x->'meta'->>'eventId')::uuid $$`,
    // Whether a row in this history entry names what is gone: the row is hidden,
    // so the entry is too. Not what the entry itself deletes or renames: it
    // carries that record, and with it the project. Not the lists of a card:
    // only its person reads that entry. 0008_history_gone.sql marks old entries.
    `create or replace function acl.names_gone(changes jsonb) returns boolean language sql stable security definer set search_path = public, pg_temp as $$
       with side as materialized (
         select item->>'entity' as kind, item->>'id' as id, x from jsonb_array_elements(changes) item cross join lateral (values (item->'before'), (item->'after')) sides(x)
       ) select exists (select 1 from side cross join lateral acl.names(kind, x) said where kind in ('meeting_proposal', 'portfolio_suggestion') and case when said like 'project:%'
           then not exists (select 1 from project where slug = substr(said, 9)) and not exists (select 1 from side own where own.kind = 'project' and 'project:' || (own.x->>'slug') = said)
           else ${idIn("said")} is null or not exists (select 1 from side own where own.id = ${idIn("said")}::text ${there
             .map(
               (table) =>
                 `union all select 1 from ${table} where id = ${idIn("said")}`,
             )
             .join(" ")}) end)
         or exists (select 1 from side join event e on e.id = (x->'meta'->>'eventId')::uuid where side.kind = 'inbox_item' and e.acl_projects @> '{${unknown}}') $$`,
    `create or replace function acl.names_hidden(kind text, x jsonb) returns boolean language plpgsql stable security definer set search_path = public, pg_temp as $$
       declare names uuid[] := array(select acl.named(kind, x)); begin
       if names = '{}' or cardinality(acl.projects(1)) = 0 then return false; end if;
       return exists (select 1 from unnest(names) n where not exists (
         select 1 from project where id = n and id not in (select acl.below_project(1))
         ${known.map((table) => `union all select 1 from ${table} where id = n and id not in (select acl.below_${table}(1))`).join(" ")})); end $$`,
    ...Object.entries(inside)
      .filter(([table]) => edges.has(table))
      .flatMap(([table, columns]) => [
        `drop policy if exists acl_named on public.${table}`,
        `create policy acl_named on public.${table} as restrictive to ${memberRole} using (not acl.names_hidden('${table}', ${row(columns)}))`,
      ]),
  ];
};

/**
 * An address is unique in the whole workspace. One that a hidden record holds
 * would be refused, and the refusal would tell of it: a new record of a
 * limited caller gets the next free address instead. Renaming: address.ts.
 */
function addresses(edges: Map<string, Edge[]>) {
  return ["project", "doc"]
    .filter((table) => edges.has(table))
    .flatMap((table) => [
      `create or replace function acl.address_${table}() returns trigger language plpgsql security definer set search_path = public, pg_temp as $$
       declare base text := rtrim(left(new.slug, 72), '-'); n int := 2; begin
         if exists (select 1 from ${table} where slug = new.slug and id in (select acl.below_${table}(1))) then
           while exists (select 1 from ${table} where slug = base || '-' || n) loop n := n + 1; end loop;
           new.slug := base || '-' || n;
         end if;
         return new; end $$`,
      `drop trigger if exists acl_address on public.${table}`,
      `create trigger acl_address before insert on public.${table} for each row when (current_user = '${memberRole}') execute function acl.address_${table}()`,
    ]);
}

/**
 * What a deletion leaves behind. A row that loses its closed project, or its
 * closed asset, belongs to nothing and would be open to everyone. `attached`
 * notes before a deletion which rows hang on something closed, by a key that
 * can be cleared; `detached` names afterwards those that survived what they
 * hung on, kept no other place, and are open now. See `keepClosed`.
 */
function detaching(
  edges: Map<string, Edge[]>,
  ids: Awaited<ReturnType<typeof identities>>,
) {
  const keys = [
    { table: "project", column: "parent_id", target: "project" },
    ...[...edges.values()].flat(),
  ].flatMap((key: Edge) => {
    const id = ids.get(key.table);
    return id &&
      !key.required &&
      !personal.has(key.table) &&
      !derived.has(key.table)
      ? [{ ...key, id: q(id.column) }]
      : [];
  });
  const refs = referenced
    .map((table) =>
      table === "project"
        ? `select 'project:' || slug from project`
        : `select '${table}:' || id from public.${q(table)}`,
    )
    .join(" union all ");
  const restore = `perform set_config('zack.outside', coalesce(outside, ''), true), set_config('zack.hidden', coalesce(hidden, ''), true);`;
  // Asks with everything hidden that is closed to anyone, whoever is calling.
  const head = `volatile security definer set search_path = public, pg_temp as $$
     #variable_conflict use_column
     declare hidden text := current_setting('zack.hidden', true); outside text := current_setting('zack.outside', true); answer jsonb;
     begin
       perform set_config('zack.outside', 'true', true), set_config('zack.known', '', true), set_config('zack.hidden', array(select acl.closed())::text, true);
       if current_setting('zack.hidden') = '{}' then ${restore} return null; end if;`;
  const tail = `${restore}
       return answer; end $$`;
  return [
    `create or replace function acl.attached() returns jsonb language plpgsql ${head}
       select jsonb_agg(jsonb_build_array(a, b, c, d)) into answer from (${keys
         .map(
           ({ table, column, target, id }) =>
             `select '${table}' a, '${column}' b, ${id}::text c, ${q(column)}::text d from public.${q(table)} where ${q(column)} in (select acl.below_${target}(1))`,
         )
         .join(" union all ")}) x;
       ${tail}`,
    `create or replace function acl.detached(before jsonb) returns jsonb language plpgsql ${head}
       with was as materialized (
         select x->>0 as a, x->>1 as b, x->>2 as c, x->>3 as d from jsonb_array_elements(before) x
       ) select coalesce(jsonb_agg(jsonb_build_object('kind', kind, 'ref', ref) order by kind, ref), '[]') into answer from (${keys
         .map(({ table, column, target, id }) => {
           const parent = ids.get(target);
           const gone =
             target === "ref"
               ? `(t.${q(column)} is null or t.${q(column)} = was.d) and was.d not in (${refs})`
               : `t.${q(column)} is null and not exists (select 1 from public.${q(target)} p where p.${q(parent?.column ?? "id")}::text = was.d)`;
           return `select '${table}' as kind, ${label(table, `t.${id}`)} as ref, was.c as id from was join public.${q(table)} t on t.${id}::text = was.c
             where was.a = '${table}' and was.b = '${column}' and ${gone} and t.${id} not in (select acl.below_${table}(1))`;
         })
         .join(" union ")}) x;
       ${tail}`,
  ];
}
/** How a refusal names a row. Meetings can be private: they are only counted. */
function label(table: string, id: string) {
  if (/^(meeting|source)/.test(table)) return "null::text";
  if (table === "idea") return "'I-' || t.num";
  if (table === "task") return "'Z-' || t.num";
  if (table === "project" || table === "doc") return "t.slug";
  return table === "asset" ? "t.title" : `${id}::text`;
}

/**
 * Drop and build in one transaction, for a start with nothing to migrate: a
 * live server on the same database never meets a gap. It needs every table to
 * itself. Waiting long for one while holding others would end in a deadlock
 * with a read, so it lets go after a moment and tries again.
 */
export async function rebuildAcl(db: Db) {
  if (!off()) await prepare(db);
  for (const end = Date.now() + 60_000; ; )
    try {
      return await db.transaction(async (tx) => {
        await tx.execute(writeLock);
        await tx.execute(sql`set local lock_timeout = '200ms'`);
        await tx.execute(
          sql`do $$ begin execute (select 'lock table ' || string_agg(oid::regclass::text, ', ' order by relkind desc, relname) || ' in access exclusive mode'
            from pg_class where (relkind = 'r' and relnamespace = 'public'::regnamespace) or (relkind = 'v' and relnamespace = to_regnamespace('acl_read'))); end $$`,
        );
        await tx.execute(sql`set local lock_timeout to default`);
        await uninstallAcl(tx);
        if (!off()) await build(tx);
      });
    } catch (error) {
      const { code } = ((error as Error).cause ?? error) as { code?: string };
      if ((code !== "55P03" && code !== "40P01") || Date.now() > end)
        throw error;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
}

/**
 * Takes the rules off. Policies hold on to the columns they name, so a later
 * migration could not drop or retype one. The tables stay closed to limited
 * callers meanwhile. Run before the migrations.
 */
export async function uninstallAcl(db: Db) {
  if (off() && (await limited(db)))
    refuse(
      "ZACK_ACL=off would open every hidden project to everyone. Remove ZACK_ACL, or first give Everyone a level in each project and take the agents' own projects away.",
    );
  await db.execute(sql`drop schema if exists acl, acl_read cascade`);
}

/**
 * Whether anything is hidden from anybody: an agent has projects of its own, or
 * there are people besides the workspace owners and a project Everyone does not
 * see. Asks the tables: the functions may be missing or broken here.
 */
async function limited(db: Db) {
  const [tables] = rows<{ exist: boolean }>(
    await db.execute(
      sql`select to_regclass('public.ours_group_project') is not null as exist`,
    ),
  );
  if (!tables.exist) return false;
  const [row] = rows<{ limited: boolean }>(
    await db.execute(
      sql`with recursive up as (
          select id, id as at, parent_id, 0 as depth from project
          union all select up.id, p.id, p.parent_id, depth + 1 from up join project p on p.id = up.parent_id where depth < 10
        ), near as (
          select distinct on (id) id, at from up where at in (select project_id from ours_group_project) order by id, depth
        ) select exists (select 1 from ours_agent_set)
          or exists (select 1 from actor where kind = 'human' and role <> 'owner' and removed_at is null)
            and exists (select 1 from project p where not exists (
              select 1 from near join ours_group_project r on r.project_id = near.at
              where near.id = p.id and r.group_id = ${everyoneId} and r.level <> 'none')) as limited`,
    ),
  );
  return row.limited;
}

/**
 * Content that leaves a closed project. Whichever operation moves a row to
 * another project, task, page ... (an undo too), the row's own trigger notes
 * the closed projects it was in when it is in none any more. rights.ts reads
 * the note once the operation is done (`acl.opened`).
 *
 * A text reference holds a project's address. While the undo of a rename runs,
 * the address is already the old one again and the project not yet, so the row
 * seems to be in none. Such a row is noted itself, and looked at at the end.
 */
function opening(
  edges: Map<string, Edge[]>,
  ids: Awaited<ReturnType<typeof identities>>,
) {
  // A bare link or a proposal shows nothing of what it pointed at.
  const exempt = new Set([...personal, ...derived]);
  const head = `language plpgsql security definer set search_path = public, pg_temp as $$`;
  const uuid = (table: string) =>
    table === "project" || ids.get(table)?.type === "uuid";
  const within = (keys: Edge[], row: string) =>
    keys
      .map(
        ({ target, column }) => `select acl.in_${target}(${row}.${q(column)})`,
      )
      .join(" union ");
  const byAddress: string[] = [];
  const statements = [
    // The closed projects a project, or a row below it, belongs to: itself,
    // when Everyone has nothing there. Deleted ones count too.
    `create or replace function acl.in_project(x uuid) returns setof uuid stable ${head} begin
       return query with recursive up as (
         select x as at, 0 as depth
         union all select coalesce(p.parent_id, d.parent_id), depth + 1 from up
           left join project p on p.id = up.at left join ours_deleted_project d on d.id = up.at and p.id is null
           where up.at is not null and depth < 10
       ), near as (
         select up.at from up where exists (select 1 from ours_group_project r where r.project_id = up.at) order by up.depth limit 1
       ) select x where x is not null and not case when exists (select 1 from near)
           then exists (select 1 from near join ours_group_project r on r.project_id = near.at where r.group_id = '${everyoneId}' and r.level <> 'none')
           else acl.standard() > 0 end;
     end $$`,
    `create or replace function acl.in_ref(x text) returns setof uuid stable ${head} begin
       return query select acl.in_project(id) from project where 'project:' || slug = x ${referenced
         .filter((table) => table !== "project" && uuid(table))
         .map(
           (table) =>
             `union select acl.in_${table}(id) from public.${q(table)} where '${table}:' || id = x`,
         )
         .join(" ")};
     end $$`,
  ];
  for (const [table, own] of edges) {
    if (table === "project") continue;
    const keys = own.filter(({ target }) => target === "ref" || uuid(target));
    if (!keys.length) continue;
    const id = ids.get(table);
    if (uuid(table) && id)
      statements.push(
        `create or replace function acl.in_${table}(x uuid) returns setof uuid stable ${head} begin
           return query select y from public.${q(table)} t cross join lateral (${within(keys, "t")}) z(y) where t.${q(id.column)} = x;
         end $$`,
      );
    statements.push(`drop trigger if exists acl_opened on public.${q(table)}`);
    if (exempt.has(table)) continue;
    const late =
      uuid(table) && id && keys.some(({ target }) => target === "ref");
    if (late)
      byAddress.push(
        `select n.project from noted n where n.kind = '${table}' and exists (select 1 from public.${q(table)} where ${q(id.column)} = n.id)
           and not exists (select acl.in_${table}(n.id))`,
      );
    const [note, list, added] = late
      ? [
          "zack.opened_rows",
          "text",
          `'${table}:' || new.${q(id.column)} || ':' || x`,
        ]
      : ["zack.opened", "uuid", "x"];
    statements.push(
      `create or replace function acl.opened_${table}() returns trigger ${head}
         declare was uuid[]; begin
           was := array(${within(keys, "old")});
           if cardinality(was) > 0 and not exists (${within(keys, "new")}) then
             perform set_config('${note}', array(select unnest(coalesce(nullif(current_setting('${note}', true), ''), '{}')::${list}[]) union select ${added} from unnest(was) x)::text, true);
           end if;
           return null; end $$`,
      `create trigger acl_opened after update of ${keys.map(({ column }) => q(column)).join(", ")} on public.${q(table)} for each row
         when (${keys.map(({ column }) => `old.${q(column)} is distinct from new.${q(column)}`).join(" or ")}) execute function acl.opened_${table}()`,
    );
  }
  // The closed projects whose content is open now; empty when there are none.
  statements.push(
    `create or replace function acl.opened() returns text volatile ${head}
       declare found uuid[] := coalesce(nullif(current_setting('zack.opened', true), ''), '{}')::uuid[];
         late text[] := coalesce(nullif(current_setting('zack.opened_rows', true), ''), '{}')::text[]; begin
         perform set_config('zack.opened', '', true), set_config('zack.opened_rows', '', true);
         ${
           byAddress.length
             ? `if cardinality(late) > 0 then
           found := array(with noted as materialized (
               select split_part(x, ':', 1) as kind, split_part(x, ':', 2)::uuid as id, split_part(x, ':', 3)::uuid as project from unnest(late) x
             ) select unnest(found) union ${byAddress.join(" union ")});
         end if;`
             : ""
         }
         return case when cardinality(found) = 0 then '' else found::text end; end $$`,
  );
  return statements;
}
