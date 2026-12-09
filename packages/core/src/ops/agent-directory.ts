import {
  and,
  desc,
  eq,
  inArray,
  isNotNull,
  isNull,
  notInArray,
  or,
  sql,
} from "drizzle-orm";
import { isAreaOn } from "../areas.ts";
import {
  actor,
  agentRun,
  apiToken,
  event,
  keyBundle,
  keyLease,
  keyVersion,
  task,
} from "../db/schema.ts";
import { agentMachines, seesConnections } from "./agent-machines.ts";
import type { RunContext } from "./define.ts";
import { searchLike } from "./fields.ts";
import { keyRef, visibleBundle } from "./key-bundles.ts";
import { requestTaskVisibility } from "./request-access.ts";

type Agent = typeof actor.$inferSelect;
const closed = ["done", "trash", "draft"] as const;
const iso = (value: string | null) =>
  value ? new Date(value).toISOString() : null;

/**
 * What another agent needs to know before it asks one: whose agent it is,
 * what it says it does, where and when it was last reachable, and what it
 * works on now.
 */
export async function agentDetails(ctx: RunContext, agents: Agent[]) {
  const ids = agents.map((item) => item.id);
  if (!ids.length) return new Map<string, Record<string, unknown>>();
  const ownerIds = [
    ...new Set(agents.flatMap((item) => (item.ownerId ? [item.ownerId] : []))),
  ];
  const owners = ownerIds.length
    ? await ctx.db
        .select({ id: actor.id, handle: actor.handle, name: actor.name })
        .from(actor)
        .where(inArray(actor.id, ownerIds))
    : [];
  const tokens = await ctx.db
    .select({
      actorId: apiToken.actorId,
      lastUsedAt: sql<string | null>`max(${apiToken.lastUsedAt})`,
    })
    .from(apiToken)
    .where(and(inArray(apiToken.actorId, ids), isNull(apiToken.revokedAt)))
    .groupBy(apiToken.actorId);
  const machines = await agentMachines(ctx.db, ids, ctx.now);
  const runner = await isAreaOn(ctx.db, "runner");
  // Machines as connection.list and worker.list show them to this caller:
  // an agent its own, a person their agents' connections and all workers.
  const shown = (row: (typeof machines)[number]) => {
    const agent = agents.find((item) => item.id === row.agentId);
    if (!agent) return false;
    if (row.via === "worker")
      return (
        runner && (ctx.actor.kind === "human" || ctx.actor.id === agent.id)
      );
    return seesConnections(ctx, agent);
  };
  const tasks = await ctx.db
    .select({
      assignee: task.assigneeId,
      num: task.num,
      title: task.title,
      status: task.status,
    })
    .from(task)
    .where(
      and(
        inArray(task.assigneeId, ids),
        notInArray(task.status, [...closed]),
        requestTaskVisibility(ctx, task.id),
      ),
    )
    .orderBy(desc(task.updatedAt));
  const runs = runner
    ? await ctx.db
        .select({ agentId: agentRun.agentId, num: task.num })
        .from(agentRun)
        .innerJoin(task, eq(task.id, agentRun.taskId))
        .where(
          and(inArray(agentRun.agentId, ids), eq(agentRun.state, "running")),
        )
    : [];
  return new Map(
    agents.map((item) => {
      const owner = owners.find((row) => row.id === item.ownerId);
      const seen = [
        tokens.find((row) => row.actorId === item.id)?.lastUsedAt ?? null,
        ...machines
          .filter((row) => row.agentId === item.id)
          .map((row) => row.lastSeen),
      ]
        .filter((value): value is string => !!value)
        .map((value) => iso(value) as string)
        .sort()
        .at(-1);
      const running = runs
        .filter((row) => row.agentId === item.id)
        .map((row) => row.num);
      return [
        item.id,
        {
          owner: owner ? { handle: owner.handle, name: owner.name } : null,
          description: item.capabilityProfile?.description || null,
          tags: item.capabilityProfile?.tags ?? [],
          reachable: {
            lastSeen: seen ?? null,
            machines: machines
              .filter((row) => row.agentId === item.id && shown(row))
              .map(({ machine, harness, via, live, lastSeen }) => ({
                machine,
                harness,
                via,
                live,
                lastSeen: iso(lastSeen),
              })),
          },
          working: tasks
            .filter((row) => row.assignee === item.id)
            .slice(0, 5)
            .map((row) => ({
              task: `Z-${row.num}`,
              title: row.title,
              status: row.status,
              ...(running.includes(row.num) ? { running: true } : {}),
            })),
        },
      ];
    }),
  );
}

/**
 * "Who has this": agents that hold a task (assigned, worked on, ran), a key
 * (granted, stored) or match words in their profile, the titles of their
 * open tasks or their Stand. Each comes with the reasons it matched.
 */
export async function whoHas(ctx: RunContext, query: string) {
  const reasons = new Map<string, string[]>();
  const add = (id: string | null, reason: string) => {
    if (!id) return;
    const list = reasons.get(id) ?? [];
    if (!list.includes(reason)) list.push(reason);
    reasons.set(id, list);
  };
  const num = /^(?:Z-)?(\d{1,9})$/i.exec(query)?.[1];
  if (num) {
    const [row] = await ctx.db
      .select()
      .from(task)
      .where(
        and(eq(task.num, Number(num)), requestTaskVisibility(ctx, task.id)),
      );
    if (row) {
      add(row.assigneeId, `assigned Z-${row.num}`);
      const runs = (await isAreaOn(ctx.db, "runner"))
        ? await ctx.db
            .selectDistinct({ id: agentRun.agentId })
            .from(agentRun)
            .where(eq(agentRun.taskId, row.id))
        : [];
      for (const run of runs) add(run.id, `ran Z-${row.num}`);
      const writers = await ctx.db
        .selectDistinct({ id: event.actorId })
        .from(event)
        .where(
          and(
            or(
              and(eq(event.entity, "task"), eq(event.entityId, row.id)),
              sql`${event.after}->>'taskId' = ${row.id}`,
            ),
            isNotNull(event.actorId),
          ),
        );
      for (const writer of writers)
        add(writer.id, `worked on Z-${row.num} (history)`);
    }
  }
  const key = /^(?:([\w.-]+)\/)?([A-Z][A-Z0-9_]{1,127})$/.exec(query);
  if (key && (await isAreaOn(ctx.db, "keys"))) {
    const [, collection, name] = key;
    const bundles = (
      await ctx.db
        .select()
        .from(keyBundle)
        .where(
          and(
            isNull(keyBundle.archivedAt),
            collection ? eq(keyBundle.name, collection) : undefined,
          ),
        )
    ).filter((bundle) => visibleBundle(ctx, bundle));
    const bundleIds = bundles.map((bundle) => bundle.id);
    const ref = (id: string) =>
      keyRef(bundles.find((bundle) => bundle.id === id) as never, name);
    if (bundleIds.length) {
      const grants = await ctx.db
        .select({ id: keyLease.requesterId, bundleId: keyLease.bundleId })
        .from(keyLease)
        .where(
          and(
            inArray(keyLease.bundleId, bundleIds),
            eq(keyLease.stage, "ready"),
            isNull(keyLease.revokedAt),
            sql`${keyLease.selected} @> array[${name}]::text[]`,
            or(
              isNull(keyLease.expiresAt),
              sql`${keyLease.expiresAt} > ${ctx.now.toISOString()}::timestamptz`,
            ),
          ),
        );
      for (const grant of grants)
        add(grant.id, `holds a grant for ${ref(grant.bundleId)}`);
      const stores = await ctx.db
        .selectDistinct({ id: event.actorId, bundleId: keyVersion.bundleId })
        .from(keyVersion)
        .innerJoin(
          event,
          and(
            eq(event.at, keyVersion.createdAt),
            sql`${event.changes} @> jsonb_build_array(jsonb_build_object('id', ${keyVersion.id}::text))`,
          ),
        )
        .where(
          and(
            inArray(keyVersion.bundleId, bundleIds),
            eq(keyVersion.name, name),
          ),
        );
      for (const store of stores)
        add(store.id, `stored ${ref(store.bundleId)}`);
    }
  }
  if (!num && !key) {
    const profiles = await ctx.db
      .select({ id: actor.id })
      .from(actor)
      .where(
        and(
          eq(actor.kind, "agent"),
          or(
            searchLike(sql`${actor.capabilityProfile}->>'description'`, query),
            searchLike(sql`${actor.capabilityProfile}->>'tags'`, query),
          ),
        ),
      );
    for (const row of profiles) add(row.id, "profile");
    const tasks = await ctx.db
      .select({ id: task.assigneeId, num: task.num })
      .from(task)
      .where(
        and(
          isNotNull(task.assigneeId),
          notInArray(task.status, [...closed]),
          requestTaskVisibility(ctx, task.id),
          or(
            searchLike(task.title, query),
            searchLike(
              sql`concat_ws(' ', ${task.stand}->>'goal', ${task.stand}->>'done', ${task.stand}->>'next', ${task.stand}->>'where')`,
              query,
            ),
          ),
        ),
      )
      .limit(20);
    for (const row of tasks) add(row.id, `works on Z-${row.num}`);
  }
  return reasons;
}
