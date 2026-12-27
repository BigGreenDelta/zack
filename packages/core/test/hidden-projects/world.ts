import { sql } from "drizzle-orm";
import { z } from "zod";
import {
  createTestDb,
  enableTestAreas,
  hideProjects,
} from "../../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type DeviceRequest,
  type GrantService,
  invokeOp,
  type OpContext,
  OpError,
  type OpInput,
  type OpName,
  operations,
  schema as s,
} from "../../src/index.ts";

/**
 * Two groups and two projects. Founders have Admin in both, the Team edits only
 * "regular", and Everyone sees none.
 * Agent A of a founder has its own set (management only), agent B of the same
 * founder too (regular only). Every operation in the registry is called, so
 * one the author adds tomorrow is checked without an edit here.
 */
const now = new Date("2026-06-10T09:00:00Z");
export let database: Awaited<ReturnType<typeof createTestDb>>;
export let boss: Actor;
export let founder: Actor;
export let tom: Actor;
export let agentA: Actor;
export let agentB: Actor;
export const ctx = (actor: Actor): OpContext => ({
  db: database.db,
  actor,
  via: actor.kind === "agent" ? "mcp" : "ui",
  now,
  tz: "Europe/Berlin",
  memoryModel: null,
  transcriber: null,
  background: database.background,
});
export const query = async <T>(text: string) =>
  ((await database.db.execute(sql.raw(text))) as unknown as { rows: T[] }).rows;

export type World = {
  word: string;
  versions: string[];
  project: string;
  ids: Set<string>;
  values: Record<string, unknown[]>;
};
/** Every id reachable from a project, read with the full role. */
async function idsOf(project: string) {
  await query(`begin`);
  try {
    await query(
      `select set_config('zack.hidden', '{${project}}', true), set_config('zack.locked', '{${project}}', true), set_config('zack.outside', 'true', true)`,
    );
    const functions = await query<{ name: string }>(
      `select proname as name from pg_proc where pronamespace = 'acl'::regnamespace and proname like 'below\\_%'`,
    );
    const byTable: Record<string, string[]> = {};
    for (const { name } of functions)
      byTable[name.slice(6)] = (
        await query<{ id: string }>(
          `select x::text as id from acl.${name}(1) x`,
        )
      ).map((row) => row.id);
    return byTable;
  } finally {
    await query(`rollback`);
  }
}

/** Sets rights as the workspace owner, who needs the full role for it. */
export async function rights<N extends OpName>(name: N, input: OpInput<N>) {
  const mode = process.env.ZACK_ACL;
  delete process.env.ZACK_ACL;
  try {
    return await callOp(ctx(boss), name, input);
  } finally {
    if (mode !== undefined) process.env.ZACK_ACL = mode;
  }
}

/** Whether the agent had its projects at the moment it was approved. */
export let approvedWithOwn: boolean | undefined;
/** A person approves an agent on the connect screen. */
export async function connect(
  person: Actor,
  choice: Pick<
    OpInput<"connection.decide">,
    "agent" | "name" | "projects" | "access"
  >,
  db: OpContext["db"] = database.db,
) {
  // The one installation of a reconnected agent; a new agent has its own.
  const known = (await db.execute(
    sql`select id from actor where handle = ${choice.agent ?? ""}`,
  )) as unknown as { rows: { id: string }[] };
  const clientId = known.rows[0]?.id ?? crypto.randomUUID();
  if (!choice.agent)
    await db.execute(
      sql`insert into oauth_client (id, client_id, redirect_uris) values (${clientId}, ${clientId}, '{}')`,
    );
  const request: DeviceRequest = {
    clientId,
    clientName: null,
    verifiedHost: null,
    requestedScopes: ["zack:work"],
    requestedAt: null,
    expiresAt: null,
    ip: null,
    userAgent: null,
    status: "pending",
  };
  const grants: GrantService = {
    deviceRequest: async () => request,
    decideDevice: async (_code, _decision, tx) => {
      const { rows } = (await tx.execute(
        sql`select acl.own_set(agent_id) as own from agent_connection where client_id = ${clientId} and revoked_at is null`,
      )) as unknown as { rows: { own: boolean }[] };
      approvedWithOwn = rows[0]?.own;
      return crypto.randomUUID();
    },
    authorizationRequest: async () => request,
    decideAuthorization: async () => "http://localhost/callback?code=c",
    revoke: async () => undefined,
  };
  const result = await callOp(
    { ...ctx(person), db, grants },
    "connection.decide",
    {
      code: "WXYZ-EFGH",
      decision: "approve",
      ...choice,
    },
  );
  await db.execute(
    sql`update agent_connection set issued_at = now() where issued_at is null`,
  );
  return result.agent as unknown as Actor;
}

/** One of everything in one project, with a word in it nobody else uses. */
async function fill(
  actor: Actor,
  agent: Actor,
  word: string,
  groups: string[],
): Promise<World> {
  const c = ctx(actor);
  const slug = `plan-${word}`;
  const text = (what: string) => `${what} ${word}`;
  // Only the workspace owner makes projects.
  await rights("project.create", {
    slug,
    name: text("Project"),
    note: text("Note"),
  });
  const projectId = (
    await query<{ id: string }>(`select id from project where slug = '${slug}'`)
  )[0].id;
  for (const group of groups)
    await rights("group.project", {
      group,
      project: slug,
      level: group === "Founders" ? "admin" : "edit",
    });
  await callOp(c, "access.limit", {
    agent: agent.handle,
    projects: [{ project: slug, level: "edit" }],
  });
  const task = await callOp(c, "task.create", {
    title: text("Prepare the figures"),
    body: text("Body"),
    project: slug,
    assignee: agent.handle,
    tags: [word],
    status: "todo",
    dueOn: "2026-06-08",
    plannedOn: "2026-06-10",
  });
  const second = await callOp(c, "task.create", {
    title: text("Call the bank"),
    project: slug,
    status: "todo",
    assignee: actor.handle,
  });
  const num = (task as { num: number }).num;
  await callOp(c, "task.link", {
    id: num,
    to: (second as { num: number }).num,
    kind: "blocks",
  });
  await callOp(c, "comment.add", {
    id: num,
    text: `${text("Comment")} @${tom.handle} @${agentB.handle}`,
  });
  const doc = `page-${word}`;
  await callOp(c, "doc.create", {
    slug: doc,
    title: text("Page"),
    bodyMd: text("Long body"),
    standMd: text("Stand"),
    aliases: [text("Alias")],
    project: slug,
  });
  await callOp(c, "doc.edit", {
    slug: doc,
    old: "Long body",
    new: "Longer body, see [[handbook]]",
  });
  const secondPage = await callOp(c, "doc.create", {
    slug: `second-${word}`,
    title: text("Second page"),
    bodyMd: `${text("See")} [[${doc}]] and [[handbook]], Z-${num}, [one](/wiki/${doc}), [two](/wiki/handbook)`,
    project: slug,
  });
  await callOp(c, "draft.save", {
    kind: "page",
    id: secondPage.id,
    replaces: secondPage.bodyMd,
    text: text("Shared draft"),
    revision: null,
  });
  await callOp(c, "field.add", {
    project: slug,
    name: text("Field"),
    kind: "choice",
    choices: [text("Red"), text("Blue")],
  });
  await callOp(c, "task.update", {
    id: num,
    customFields: { [text("Field")]: text("Red") },
  });
  // Both land on a card of the page's owner.
  await callOp(ctx(agent), "doc.report", {
    doc,
    text: text("The price is missing"),
    looked: text("Searched"),
  });
  await callOp(ctx(agent), "doc.update", {
    slug: `second-${word}`,
    title: text("Better title"),
    // A person decides about the kind, so this waits.
    kind: "entity",
    reason: text("Clearer"),
  });
  await callOp(c, "timeline.add", {
    title: text("Milestone"),
    project: slug,
    kind: "milestone",
  });
  await callOp(c, "source.ingest", {
    kind: "manual",
    title: text("Source"),
    text: text("Source text long enough to keep"),
    project: slug,
    extract: "agent",
  });
  const idea = await callOp(c, "idea.create", {
    title: text("Idea"),
    summary: text("Summary"),
    project: slug,
    owner: actor.handle,
  });
  const ideaNum = (idea as { num: number }).num;
  await callOp(c, "idea.vote", { id: ideaNum });
  await callOp(c, "assumption.add", {
    idea: ideaNum,
    statement: text("They pay"),
    kind: "zahlen",
  });
  const asset = await callOp(c, "asset.create", {
    title: text("Product"),
    kind: "produkt",
    status: "aktiv",
    project: slug,
    tags: [word],
  });
  await callOp(c, "time.add", {
    task: num,
    description: text("Worked"),
    date: "2026-06-09",
    duration: "2h",
  });
  await callOp(c, "time.start", {
    task: num,
    description: text("Running"),
  }).catch(() => undefined);
  await callOp(c, "win.add", {
    sentence: text("Win"),
    of: `asset:${(asset as { id: string }).id}`,
  }).catch(() => undefined);
  await callOp(ctx(agent), "request.ask", {
    activity: text("Activity"),
    blocker: text("Blocker"),
    question: text("Question"),
    options: [text("One"), text("Two")],
    recommended: text("One"),
    reason: text("Reason"),
    fallback: text("One"),
    deadline: "2026-06-11T09:00:00Z",
    task: num,
  } as never).catch((error) => {
    problems.push(`request.ask: ${(error as Error).message}`);
  });
  // The rest: one row per table that follows a project and is still empty.
  for (let round = 0; round < 3; round++)
    await fillTables(projectId, word, agent);
  const byTable = await idsOf(projectId);
  const ids = new Set(
    Object.values(byTable)
      .flat()
      .filter((id) => id.length > 30),
  );
  ids.add(projectId);
  // A registration carries its person's id.
  for (const { id } of await query<{ id: string }>(`select id from actor`))
    ids.delete(id);
  const first = (table: string) => byTable[table]?.[0];
  return {
    word,
    project: projectId,
    versions: byTable.doc_version,
    ids,
    values: {
      slug: [slug, doc],
      text: [word, slug, doc, text("Project"), text("Page"), text("Alias")],
      number: [num, ideaNum],
      id: [
        projectId,
        ...Object.keys(byTable).map(first).filter(Boolean),
      ] as string[],
      ref: [
        `task:${num}`,
        `idea:${ideaNum}`,
        `asset:${first("asset")}`,
        `Z-${num}`,
      ],
    },
  };
}
export const problems: string[] = [];
const seen = new Set<string>();

type Column = {
  name: string;
  type: string;
  required: boolean;
  target: string | null;
  label: string | null;
};
async function fillTables(projectId: string, word: string, agent: Actor) {
  const byTable = await idsOf(projectId);
  const tables = Object.keys(byTable).filter((table) => table !== "project");
  for (const table of tables) {
    if (byTable[table].length) continue;
    const columns = await query<Column>(`
      select a.attname as name, format_type(a.atttypid, a.atttypmod) as type,
        a.attnotnull and not a.atthasdef and a.attidentity = '' as required,
        (select t.relname from pg_constraint k join pg_class t on t.oid = k.confrelid
          where k.conrelid = a.attrelid and k.contype = 'f' and k.conkey = array[a.attnum]) as target,
        (select e.enumlabel from pg_enum e where e.enumtypid = a.atttypid order by e.enumsortorder limit 1) as label
      from pg_attribute a where a.attrelid = 'public.${table}'::regclass and a.attnum > 0 and not a.attisdropped`);
    const values: Record<string, string> = {};
    for (const column of columns) {
      const parent =
        column.target === "project"
          ? projectId
          : column.target && byTable[column.target]?.[0];
      if (column.name === "id" && !column.target) continue;
      if (/_on$|^skipped$/.test(column.name) && !column.required) continue;
      if (parent && !/parent|recovery|reply/.test(column.name))
        values[column.name] = `'${parent}'`;
      else if (
        column.target === "actor" &&
        column.name !== "id" &&
        column.required
      )
        // Everything personal is Tom's: the hardest case for the hidden project.
        values[column.name] =
          `'${/owner|creator|agent|requester/.test(column.name) ? (column.name === "agent_id" ? agent.id : founder.id) : tom.id}'`;
      else if (column.target && column.name === "id")
        values[column.name] =
          `(select a.id from public."${column.target}" a where not exists (select 1 from public."${table}" t where t.id = a.id) limit 1)`;
      else if (column.target && column.required)
        values[column.name] =
          `(select id from public."${column.target}" limit 1)`;
      else if (column.target) continue;
      else if (table === "ours_project_prefix" && column.name === "prefix")
        values[column.name] = `'${word.toUpperCase().slice(0, 10)}'`;
      else if (table === "crm_interaction" && column.name === "kind")
        values[column.name] = "'note'";
      else if (
        column.type === "text" &&
        !/_ref$|state|status|op$|stage/.test(column.name)
      )
        values[column.name] = `'${column.name} ${word}'`;
      else if (!column.required) continue;
      else if (column.name === "stage") values[column.name] = "'lead'";
      else if (column.name === "from_ref")
        values[column.name] = `'project:plan-${word}'`;
      else if (column.name === "to_ref")
        values[column.name] = `'asset:${byTable.asset?.[0]}'`;
      else if (column.label) values[column.name] = `'${column.label}'`;
      else if (column.type === "text") values[column.name] = `'${word}'`;
      else if (column.type === "uuid")
        values[column.name] = "gen_random_uuid()";
      else if (column.type === "jsonb") values[column.name] = "'{}'";
      else if (column.type === "boolean") values[column.name] = "false";
      else if (column.type.endsWith("[]")) values[column.name] = "'{}'";
      else if (/int|numeric|double/.test(column.type))
        values[column.name] = column.name === "threshold" ? "75" : "1";
      else values[column.name] = `'${now.toISOString()}'`;
    }
    const insert = `insert into public."${table}" (${Object.keys(values)
      .map((name) => `"${name}"`)
      .join(", ")}) values (${Object.values(values).join(", ")}) returning *`;
    try {
      const [row] = await query<{ id?: string; cursor?: number }>(insert);
      byTable[table] = [String(row.id ?? row.cursor)];
      seen.add(table);
    } catch (error) {
      seen.delete(table);
      problems.push(
        `${table}: ${((error as { cause?: Error }).cause ?? (error as Error)).message}`,
      );
    }
  }
}

const dates: Record<string, unknown> = {
  from: "2026-06-01",
  to: "2026-06-30",
  week: "2026-06-08",
  groupBy: ["project", "task"],
};
/** What an operation needs besides the value under test. */
const examples: Record<string, Record<string, unknown>> = {
  "access.sees": { actor: "tom" },
  "time.phrase": { text: "2h yesterday" },
  "time.parse": { text: "yesterday" },
  "docs.get": { name: "operations" },
  "run.preview": {
    executor: "codex",
    runner: "runner",
    repo: "repo",
    baseCommit: "a".repeat(40),
  },
};
/** Inputs that point every field at the given project's rows. */
export function* inputs(
  op: (typeof operations)[number],
  world: World,
  brief = false,
) {
  const shape = op.input.shape as Record<
    string,
    { safeParse(v: unknown): { success: boolean }; isOptional?(): boolean }
  >;
  const names = Object.keys(shape);
  const choices = (z.toJSONSchema(op.input, {
    io: "input",
    unrepresentable: "any",
  }).properties ?? {}) as Record<
    string,
    { enum?: unknown[]; anyOf?: { enum?: unknown[] }[] }
  >;
  const accepts = (name: string, value: unknown) =>
    shape[name].safeParse(value).success;
  const candidates = (name: string) =>
    [
      ...world.values.text,
      ...world.values.number,
      ...world.values.ref,
      // Only an id field gets one row id of every table.
      ...(/id$/i.test(name) || !accepts(name, "word")
        ? world.values.id
        : world.values.id.slice(0, 1)),
      world.values.text.slice(0, 1),
      [world.values.slug[0]],
      dates[name],
      examples[op.name]?.[name],
      ...(
        choices[name]?.enum ??
        choices[name]?.anyOf?.flatMap((item) => item.enum ?? []) ??
        []
      ).slice(0, 2),
      ["word"],
      "2026-06-10",
      "2026-06-10T10:00:00Z",
      "1h",
      1,
      true,
      {},
    ].filter((value) => value !== undefined && accepts(name, value));
  const required = names.filter(
    (name) => !shape[name].safeParse(undefined).success,
  );
  const base: Record<string, unknown> = {};
  for (const name of required)
    base[name] =
      examples[op.name]?.[name] ?? dates[name] ?? candidates(name)[0];
  const tried = new Set<string>();
  const give = (input: Record<string, unknown>) => {
    const key = JSON.stringify(input);
    if (tried.has(key) || !op.input.safeParse(input).success) return false;
    tried.add(key);
    return true;
  };
  if (give(base)) yield base;
  // Two fields that only work together.
  if (op.name === "doc.version")
    for (const version of world.versions)
      yield { slug: world.values.slug[1], version };
  for (const name of names) {
    if (["seconds", "clear", "idempotencyKey"].includes(name)) continue;
    const values = candidates(name);
    // A write is slower to check: an optional field gets the project, a page,
    // a task and an id, not every row.
    const some =
      brief && !required.includes(name)
        ? [
            world.values.slug[0],
            world.values.slug[1],
            world.values.number[0],
            world.project,
          ].filter((value) => values.includes(value))
        : values;
    for (const value of some) {
      const input = { ...base, [name]: value };
      if (give(input)) yield input;
    }
  }
}

export async function answer(
  actor: Actor,
  name: string,
  input: Record<string, unknown>,
) {
  try {
    const extra = name === "request.wait" ? { seconds: 0 } : {};
    return (
      JSON.stringify(
        await invokeOp(ctx(actor), name, { ...input, ...extra }),
      ) ?? ""
    );
  } catch (error) {
    if (!(error instanceof OpError))
      return `CRASH ${(error as { cause?: Error }).cause?.message ?? (error as Error).message}`;
    return JSON.stringify([
      error.code,
      error.message,
      error.hint,
      error.details,
    ]);
  }
}
/** The answer may repeat what the caller typed; everything else counts. */
export function trace(
  text: string,
  input: Record<string, unknown>,
  world: World,
) {
  // This one repeats single words of the sentence it could not place.
  if (text.startsWith('{"action"') && typeof input.text === "string")
    for (const word of input.text.split(" "))
      text = text.replaceAll(` ${word} `, " ").replaceAll(`"${word}"`, '""');
  let rest = text;
  const typed = Object.values(input).flat().map(String);
  // A new project's or page's address is made from the name just typed.
  typed.push(
    ...typed.map((value) => value.toLowerCase().replace(/[^a-z0-9]+/g, "-")),
  );
  for (const value of typed.sort((a, b) => b.length - a.length))
    if (value.length > 2) rest = rest.split(value).join("");
  const at = rest.toLowerCase().indexOf(world.word);
  if (at >= 0) return rest.slice(Math.max(0, at - 80), at + 40);
  for (const id of world.ids)
    if (rest.includes(id))
      return `id ${id} ${rest.slice(Math.max(0, rest.indexOf(id) - 60), rest.indexOf(id))}`;
}

export const reads = operations.filter((op) => op.kind === "read");
export let regular: World;
export let management: World;
export let before: Map<string, string>;
export type Viewer = "tom" | "agentB";
export async function everything(who: Viewer, world: World) {
  const actor = who === "tom" ? tom : agentB;
  const all = new Map<string, string>();
  for (const op of reads)
    for (const input of inputs(op, world))
      all.set(
        `${op.name} ${JSON.stringify(input)}`,
        await answer(actor, op.name, input),
      );
  return all;
}

/** `compare`: whose reads to answer once before the hidden project exists. */
export async function createWorld(compare?: Viewer) {
  process.env.ZACK_REQUEST_SECRET_KEY = Buffer.alloc(32, 7).toString("base64");
  database = await createTestDb();
  await hideProjects(database.db);
  await enableTestAreas(database.db);
  const people = await database.db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", handle: "boss", name: "Bo" },
      { kind: "human", role: "member", handle: "fee", name: "Fee" },
      { kind: "human", role: "member", handle: "tom", name: "Tom" },
    ])
    .returning();
  [boss, founder, tom] = people;
  [agentA, agentB] = await database.db
    .insert(s.actor)
    .values([
      {
        kind: "agent",
        handle: "agent-a",
        name: "Agent A",
        ownerId: founder.id,
      },
      {
        kind: "agent",
        handle: "agent-b",
        name: "Agent B",
        ownerId: founder.id,
      },
    ])
    .returning();
  await query(
    `insert into oauth_client (id, client_id, redirect_uris) select id, id, '{}' from actor where kind = 'agent'`,
  );
  await query(
    `insert into idea_round (created_by, minutes, votes_each, ends_at) values ('${boss.id}', 60, 3, '2026-06-10T10:00:00Z')`,
  );
  // Each gets its project once that exists (fill).
  for (const { handle } of [agentA, agentB])
    await connect(founder, { agent: handle, projects: [] });
  await callOp(ctx(boss), "doc.create", {
    slug: "handbook",
    title: "Handbook",
    bodyMd: "Open to all.",
  });
  for (const [group, person] of [
    ["Founders", "fee"],
    ["Team", "tom"],
  ]) {
    await rights("group.create", { name: group });
    await rights("group.member", { group, person, member: true });
  }
  regular = await fill(founder, agentB, "kolibriwort", ["Founders", "Team"]);
  if (compare) before = await everything(compare, regular);
  management = await fill(founder, agentA, "quarzmond", ["Founders"]);
}

/** A fingerprint of everything in a project, and of what is in none. */
async function fingerprint(tx: OpContext["db"], world: World) {
  const run = async <T>(text: string) =>
    ((await tx.execute(sql.raw(text))) as unknown as { rows: T[] }).rows;
  await run(
    `select set_config('role', 'none', true), set_config('zack.hidden', '{${world.project}}', true), set_config('zack.locked', '{${world.project}}', true), set_config('zack.outside', 'true', true)`,
  );
  tables ??= (
    await run<{ name: string; key: string }>(
      `select substr(p.proname, 7) as name, a.attname as key from pg_proc p
       join pg_index i on i.indrelid = to_regclass('public.' || substr(p.proname, 7)) and i.indisprimary
       join pg_attribute a on a.attrelid = i.indrelid and a.attnum = i.indkey[0]
       where p.pronamespace = 'acl'::regnamespace and p.proname like 'below\\_%' order by 1`,
    )
  ).filter(({ name }) => !bookkeeping.has(name));
  const [row] = await run<Record<string, string>>(
    `select ${tables
      .map(
        ({ name, key }) =>
          `(select md5(coalesce(string_agg(t::text, '' order by t.${key}::text), '')) from public."${name}" t where ${key} in (select acl.below_${name}(1))) as "${name}"`,
      )
      .concat(
        [
          "task",
          "doc",
          "source",
          "idea",
          "asset",
          "routine",
          "meeting",
          "timeline_entry",
          "time_entry",
          "project",
        ].map(
          (name) =>
            `(select count(*)::text from public."${name}"${name === "project" ? "" : " where project_id is null"}) as "outside ${name}"`,
        ),
      )
      .join(", ")}`,
  );
  return row;
}
let untouched: Record<string, string> | undefined;
let tables: { name: string; key: string }[] | undefined;
/** Rows about the caller, not about the project. */
const bookkeeping = new Set([
  "relay_unread",
  "ai_usage",
  "session_wake",
  "session_signal",
]);
export const writes = operations.filter((op) => op.kind !== "read");

/** Calls a write in this transaction, which the caller takes back. */
export async function call(
  tx: OpContext["db"],
  actor: Actor,
  name: string,
  input: Record<string, unknown>,
) {
  const jobs: Promise<void>[] = [];
  const background = (job: Promise<void>) => void jobs.push(job);
  try {
    await tx.transaction((inner) =>
      invokeOp({ ...ctx(actor), db: inner, background }, name, input),
    );
    await Promise.allSettled(jobs);
    return { refused: false };
  } catch {
    return { refused: true };
  }
}

/** Calls a write, reports what it did to the project, and takes it back. */
export async function attempt(
  actor: Actor,
  name: string,
  input: Record<string, unknown>,
  world: World,
) {
  let text = "";
  let changed: string[] = [];
  let refused = false;
  const jobs: Promise<void>[] = [];
  await database.db
    .transaction(async (tx) => {
      // Every attempt is taken back, so the state before is always the same.
      untouched ??= await fingerprint(tx, world);
      const before = untouched;
      try {
        text =
          JSON.stringify(
            await invokeOp(
              {
                ...ctx(actor),
                db: tx,
                background: (job) => void jobs.push(job),
              },
              name,
              input,
            ),
          ) ?? "";
      } catch (error) {
        if (!(error instanceof OpError))
          text = `CRASH ${(error as { cause?: Error }).cause?.message ?? (error as Error).message}`;
        else refused = error.code !== "conflict";
        if (error instanceof OpError)
          text = JSON.stringify([
            error.code,
            error.message,
            error.hint,
            error.details,
          ]);
      }
      await Promise.allSettled(jobs);
      // A refused operation was rolled back; a conflict can keep a receipt.
      if (refused || text.startsWith("CRASH")) throw new Error("take back");
      const after = await fingerprint(tx, world).catch(() => before);
      changed = Object.keys(before).filter((key) => before[key] !== after[key]);
      throw new Error("take back");
    })
    .catch((error: Error) => {
      if (error.message !== "take back") text ||= `CRASH ${error.message}`;
    });
  return { text, changed };
}
