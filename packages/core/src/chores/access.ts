import { and, eq, inArray, isNull, sql } from "drizzle-orm";
import { mayEdit, readFor, sameReaders } from "../acl/recipients.ts";
import type { MemoryJobInput } from "../ai/memory.ts";
import type { assemblePrompt } from "../ai/prompt.ts";
import { isAreaOn } from "../areas.ts";
import { type Db, resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { choreAgent } from "../db/schema-ours.ts";
import type { Chore, Subject } from "./types.ts";

type Input = ReturnType<typeof assemblePrompt>["data"];
type Wiki = Extract<Subject, { kind: "wiki" }>;
type Personal = Extract<Subject, { kind: "personal" }>;

export const active = sql`a.kind = 'agent' and a.disabled_at is null and a.removed_at is null
  and p.kind = 'human' and p.disabled_at is null and p.removed_at is null`;

/** The chores an agent is working on now. */
const running = (now: Date) =>
  sql`(select count(*) from ours_chore busy where busy.agent_id=a.id and busy.state='leased' and busy.lease_end>${now.toISOString()})`;

export function present(now: Date) {
  return sql`(c.seen_at > ${new Date(+now - 120_000).toISOString()} or ${running(now)}>0)`;
}

/** Filing goes to the agents their person switched on for chores; to any of
 * their agents only while none is switched on. */
export const chosen = sql`(c.enabled or not exists (
  select 1 from ours_chore_agent o join actor b on b.id=o.agent_id
  where b.owner_id=p.id and o.enabled and b.disabled_at is null and b.removed_at is null))`;

export function online(now: Date) {
  return sql`${present(now)} and
    (c.pause_until is null or c.pause_until <= ${now.toISOString()}) and
    ((c.connection_id is null and exists (select 1 from api_token t where t.actor_id=a.id
      and t.revoked_at is null and not exists (select 1 from ours_token_limit l where l.token_id=t.id)))
     or exists (select 1 from agent_connection k
       where k.id=c.connection_id and k.agent_id=a.id and k.owner_id=p.id and k.revoked_at is null
       and k.issued_at is not null and (k.expires_at is null or k.expires_at > ${now.toISOString()})
       and k.scopes && array['zack:work','zack:admin']))`;
}

/** Resolve the records under the actual reader's role. Missing rows fail closed.
 * A cross-project citation also counts towards the scope of the job. */
export async function wikiProjects(
  db: Db,
  subject: Wiki,
  data: string,
  agent?: string,
) {
  const ids = subject.pages.map((p) => p.id);
  const docs = await db
    .select()
    .from(s.doc)
    .where(and(inArray(s.doc.id, ids), isNull(s.doc.archivedAt)));
  if (
    !subject.pages.every((p) =>
      docs.some((d) => d.id === p.id && d.updatedAt === p.updatedAt),
    )
  )
    return null;
  if (ids.length === 2 && !(await sameReaders(db, ids[0], ids[1]))) return null;
  const projects = new Set(docs.map((d) => d.projectId));
  const input: MemoryJobInput[keyof MemoryJobInput] = JSON.parse(data);
  const refs =
    "sources" in input
      ? input.sources.map((source) => source.ref)
      : "entries" in input
        ? input.entries.map((e) => `entry:${e.id}`)
        : [];
  if (refs.length) {
    const rows = resultRows<{ ref: string; project: string | null }>(
      await db.execute(sql`
      with refs as (select jsonb_array_elements_text(${JSON.stringify(refs)}::jsonb) ref)
      select ref,d.project_id as project from refs join doc_entry e on ref='entry:'||e.id
        join doc d on d.id=e.doc_id where e.review_state='accepted'
      union all select ref,t.project_id from refs join task t on ref='Z-'||t.num
      union all select ref,t.project_id from refs join comment c on ref='comment:'||c.id join task t on t.id=c.task_id
      union all select ref,x.project_id from refs join source x on ref='source:'||x.id
        join actor uploader on uploader.id=x.created_by
        left join meeting m on m.source_id=x.id
        where (m.id is null or m.shared_at is not null)
          and (${agent ?? null}::uuid is null or x.kind='manual' or
            coalesce(m.owner_id,uploader.owner_id,uploader.id)=(select owner_id from actor where id=${agent ?? null}::uuid))
    `),
    );
    if (rows.length !== refs.length) return null;
    for (const row of rows) if (row.project) projects.add(row.project);
    if ("entries" in input) {
      const entries = await db
        .select()
        .from(s.docEntry)
        .where(
          and(
            eq(s.docEntry.docId, ids[0]),
            inArray(
              s.docEntry.id,
              input.entries.map((e) => e.id),
            ),
          ),
        );
      if (
        !input.entries.every((e) =>
          entries.some(
            (r) => r.id === e.id && e.text === r.text && e.source === r.source,
          ),
        )
      )
        return null;
    }
  }
  return projects.has(null)
    ? []
    : [...projects].filter((x): x is string => !!x).sort();
}

export async function sourceOwner(
  db: Db,
  id: string,
  status: "processing" | "ready" = "processing",
) {
  const [row] = resultRows<{
    person: string;
    project: string | null;
    attempt: string;
    meeting: string | null;
  }>(
    await db.execute(sql`select coalesce(m.owner_id,case when a.kind='human' then a.id else a.owner_id end) person,
      coalesce(m.project_id,x.project_id) project, x.meta->>'processingAttempt' attempt, m.id meeting
      from source x join actor a on a.id=x.created_by left join meeting m on m.source_id=x.id
      where x.id=${id} and x.status=${status} and m.meta->>'deletedAt' is null`),
  );
  return row;
}

/** Whether what this agent makes of the source could not stay in its project. */
async function outOfProject(db: Db, id: string, project: string | null) {
  if (project) return !(await mayEdit(db, id, "project", project));
  return (
    process.env.ZACK_ACL !== "off" &&
    resultRows(await db.execute(sql`select 1 where acl.own_set(${id})`))
      .length > 0
  );
}

async function filingProblem(
  db: Db,
  id: string,
  subject: Extract<Subject, { kind: "file" }>,
): Promise<"changed" | "access" | null> {
  if (!(await isAreaOn(db, "wiki"))) return "changed";
  const owner = await sourceOwner(db, subject.source, "ready");
  if (owner?.person !== subject.person) return "access";
  return (await outOfProject(db, id, owner.project)) ? "access" : null;
}

async function personalProblem(
  db: Db,
  id: string,
  subject: Personal,
  data: string,
  answering: boolean,
): Promise<"changed" | "access" | null> {
  const owner = await sourceOwner(db, subject.source);
  if (!owner || owner.person !== subject.person) return "access";
  if (owner.attempt !== subject.attempt) return "changed";
  if (owner.meeting && !(await isAreaOn(db, "meetings"))) return "changed";
  if (await outOfProject(db, id, owner.project)) return "access";
  const input: Input = JSON.parse(data);
  const tasks = [
    ...input.recentDoneTasks,
    ...input.openTasks,
    ...(input.previousMeetingOpenTasks ?? []),
  ];
  const projects = input.projects;
  if (projects.length) {
    const visible = await db
      .select()
      .from(s.project)
      .where(
        inArray(
          s.project.slug,
          projects.map((p) => p.slug),
        ),
      );
    for (const p of projects) {
      const current = visible.find((v) => v.slug === p.slug);
      if (!current) return "access";
      if (
        !answering &&
        (current.name !== p.name || current.statusText !== p.statusText)
      )
        return "changed";
    }
    // Each catalog project is a possible destination for a generated draft.
    if (
      process.env.ZACK_ACL !== "off" &&
      resultRows(
        await db.execute(sql`
      select 1 from acl.locked_for(${id}) x join project p on p.id=x
      where p.slug in (${sql.join(
        projects.map((p) => sql`${p.slug}`),
        sql`,`,
      )}) limit 1`),
      ).length
    )
      return "access";
  }
  if (tasks.length) {
    const visible = await db
      .select({ num: s.task.num, title: s.task.title })
      .from(s.task)
      .where(
        inArray(
          s.task.num,
          tasks.map((t) => t.num),
        ),
      );
    const titles = new Map(visible.map((t) => [t.num, t.title]));
    for (const task of tasks) {
      if (!titles.has(task.num)) return "access";
      if (!answering && titles.get(task.num) !== task.title) return "changed";
    }
  }
  const [source] = await db
    .select()
    .from(s.source)
    .where(eq(s.source.id, subject.source));
  if (!source) return "access";
  if (
    !source.text.includes(input.sourceText) ||
    source.title !== input.sourceTitle
  )
    return "changed";
  if (source.kind === "voice") {
    const [task] = await db
      .select()
      .from(s.task)
      .where(eq(s.task.sourceId, source.id));
    if (!task || !(await mayEdit(db, id, "task", task.id))) return "access";
  }
  return null;
}

async function readProblem(
  db: Db,
  row: Chore,
  id: string,
  answering = false,
): Promise<"changed" | "access" | null> {
  const { subject, request } = row;
  if (subject.kind === "file")
    return readFor(db, id, (tx) => filingProblem(tx, id, subject));
  if (!request) return "changed";
  return readFor(db, id, async (tx) => {
    if (subject.kind === "personal")
      return personalProblem(tx, id, subject, request.data, answering);
    if (!(await isAreaOn(tx, "wiki"))) return "changed";
    const projects = await wikiProjects(tx, subject, request.data, id);
    return projects !== null && projects.join() === row.projects.join()
      ? null
      : "access";
  });
}

type Choice = { holder?: string; free?: boolean; paused?: boolean };

export async function choose(db: Db, row: Chore, now: Date, options?: Choice) {
  return (await selectAgent(db, row, now, options)).id;
}

/** Candidates are ordered by the nearest ancestor, then the owner's order.
 * Rechecking an answer ignores presence and other listeners' priority. */
export async function selectAgent(
  db: Db,
  row: Chore,
  now: Date,
  { holder, free, paused }: Choice = {},
) {
  const personal = row.subject.kind !== "wiki";
  // The facts kept so far may come from pages another agent cannot see.
  const reading =
    row.subject.kind === "file" && row.subject.part > 0 ? row.agentId : null;
  const scope = row.projects.length === 1 ? row.projects[0] : null;
  const candidates = resultRows<{ id: string }>(
    await db.execute(sql`
    select a.id from actor a join actor p on p.id=a.owner_id join ours_chore_agent c on c.agent_id=a.id
    ${
      personal
        ? sql``
        : sql`join ours_chore_pick pick on pick.agent_id=a.id
       left join ${process.env.ZACK_ACL === "off" ? sql`(with recursive parents(at,depth) as (select ${scope}::uuid,0 union all select p.parent_id,depth+1 from project p join parents on parents.at=p.id where depth<10) select * from parents)` : sql`(select at,depth from acl.chain() where project_id=${scope}::uuid)`} path on path.at=pick.project_id`
    }
    where ${active}
      and ${row.subject.kind !== "wiki" ? sql`p.id=${row.subject.person}` : sql`c.enabled and (pick.project_id is null or path.at is not null)`}
      and ${holder ? sql`a.id=${holder}` : paused ? sql`c.pause_until > ${now.toISOString()}` : online(now)}
      ${row.subject.kind === "file" && !holder ? sql`and ${chosen}` : sql``}
      ${reading ? sql`and a.id=${reading}` : sql``}
      ${free ? sql`and ${running(now)}<c.at_once` : sql``}
    order by ${holder ? sql`` : sql`(a.id is not distinct from ${row.agentId}::uuid),`}
    ${personal ? sql`c.seen_at desc` : sql`path.depth nulls last,pick.position`},a.id
  `),
  );
  let reason: "timeout" | "changed" | "access" = holder ? "access" : "timeout";
  for (const id of new Set(candidates.map((c) => c.id))) {
    const problem = await readProblem(db, row, id, !!holder);
    if (!problem) return { id, reason: null };
    if (reason !== "changed") reason = problem;
  }
  return { id: null, reason };
}

export async function seen(
  db: Db,
  id: string,
  connectionId: string | null,
  now: Date,
) {
  const values = { agentId: id, connectionId, seenAt: now.toISOString() };
  await db
    .insert(choreAgent)
    .values(values)
    .onConflictDoUpdate({ target: choreAgent.agentId, set: values });
}
