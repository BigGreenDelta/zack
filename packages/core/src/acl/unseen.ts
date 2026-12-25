import {
  and,
  eq,
  getTableColumns,
  getTableName,
  inArray,
  or,
  sql,
} from "drizzle-orm";
import type { AnyPgColumn, AnyPgTable } from "drizzle-orm/pg-core";
import { type Db, resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { conflict } from "../errors.ts";
import type { Entity, Row } from "../events.ts";
import type { RunContext } from "../ops/define.ts";
import { stillNamed } from "./deletions.ts";
import { asServer } from "./identity.ts";
import { memberRole, unknown } from "./install.ts";

/**
 * Before a project, asset or idea goes for good: the connections and wins that
 * name it and that the caller may not see, because they also hang on something
 * hidden from them. The caller's own deletion did the visible ones already.
 * They go to the target too. Without one they are removed, the wins as well:
 * left behind, they would be open to whoever sees their other end.
 *
 * The history has them as an entry of their own, hidden from this caller, whose
 * undo does not bring them back: the workspace owner can undo that entry. An
 * area that is switched off does not stop them: the refusal would tell of them.
 */
export function releaseUnseen(
  ctx: Pick<RunContext, "db" | "audit">,
  refs: string[],
  target?: string,
) {
  return asServer(ctx.db, async () => {
    const at = (places: string[]) =>
      ctx.db.query.portfolioLink.findMany({
        where: or(
          inArray(s.portfolioLink.from, places),
          inArray(s.portfolioLink.to, places),
        ),
      });
    const links = await at(refs);
    const wins = await ctx.db.query.win.findMany({
      where: inArray(s.win.of, refs),
    });
    if (!links.length && !wins.length) return;
    const audit = ctx.audit.sibling(true);
    const key = (row: { from: string; to: string; label: string }) =>
      JSON.stringify([row.from, row.to, row.label]);
    const taken = new Set((target ? await at([target]) : []).map(key));
    const follow = (ref: string) =>
      target && refs.includes(ref) ? target : ref;
    for (const link of links) {
      const moved = { from: follow(link.from), to: follow(link.to) };
      const place = key({ ...link, ...moved });
      if (!target || moved.from === moved.to || taken.has(place))
        await audit.remove("portfolio_link", link);
      else await audit.update("portfolio_link", link, moved);
      taken.add(place);
    }
    for (const win of wins)
      if (target) await audit.update("win", win, { of: target });
      else await audit.remove("win", win);
    await audit.flush("Moved what else named a deleted record.");
  });
}

type Named = AnyPgTable & { id: AnyPgColumn };
/** What can name a record by a key of its own while it hangs on another project. */
const naming: { [E in Entity]?: [Entity, Named, string][] } = {
  source: [
    ["win", s.win, "sourceId"],
    ["idea", s.idea, "sourceId"],
    ["portfolio_suggestion", s.portfolioSuggestion, "sourceId"],
    ["task", s.task, "sourceId"],
    ["timeline", s.timelineEntry, "sourceId"],
  ],
  asset: [
    ["win", s.win, "contactId"],
    ["routine", s.routine, "assetId"],
  ],
  idea: [["task", s.task, "ideaId"]],
  experiment: [["task", s.task, "experimentId"]],
  playbook: [["experiment", s.experiment, "playbookId"]],
  project: [
    ["idea", s.idea, "promotedProjectId"],
    ["timeline", s.timelineEntry, "projectId"],
    ["task", s.task, "projectId"],
  ],
  doc: [
    ["task", s.task, "playbookDocId"],
    ["routine", s.routine, "playbookDocId"],
  ],
  task: [
    ["task_link", s.taskLink, "fromId"],
    ["task_link", s.taskLink, "toId"],
    ["timeline", s.timelineEntry, "taskId"],
    ["routine_run", s.routineRun, "taskId"],
  ],
};
const takenBack = new Error("Only tried.");
/** Nothing else is lost with one of these. */
const removable = new Set<Entity>(["win", "portfolio_suggestion", "timeline"]);

/**
 * The same for what names it by a key: the database would refuse the deletion,
 * and tell of it. It lets go, or is removed where it cannot be without. A row
 * that somebody could read only then is removed too, or, when more hangs on
 * it, still stops the deletion. What the caller sees is the caller's to clear.
 *
 * With a target, what is in a project goes there, as the visible content does.
 */
export async function detachUnseen(
  ctx: Pick<RunContext, "db" | "audit">,
  entity: Entity,
  ids: string[],
  target?: Row<"project">,
) {
  const keys = (naming[entity] ?? [])
    .filter(([, , field]) => !target || field === "projectId")
    .map(([kind, table, field]) => {
      const column = getTableColumns(table)[field] as AnyPgColumn;
      return { kind, table, field, column };
    });
  if (!ids.length || !keys.length || !(await isLimited(ctx.db))) return;
  // One question for all keys: undoing many creations comes here for each.
  const find = async () =>
    resultRows<{ key: string; id: string }>(
      await ctx.db.execute(
        sql.join(
          keys.map(
            ({ table, field, column }) =>
              sql`select ${`${getTableName(table)}.${field}`}::text as key, ${table.id}::text as id from ${table} where ${column} = any(${`{${ids.join(",")}}`}::uuid[])`,
          ),
          sql` union all `,
        ),
      ),
    );
  const all = await asServer(ctx.db, find);
  if (!all.length) return;
  const seen = new Set((await find()).map(({ key, id }) => key + id));
  const audit = ctx.audit.sibling(true);
  for (const { kind, table, field, column } of keys) {
    const unseen = all
      .filter(({ key, id }) => !seen.has(key + id))
      .filter(({ key }) => key === `${getTableName(table)}.${field}`)
      .map(({ id }) => id);
    if (!unseen.length) continue;
    await asServer(ctx.db, async () => {
      // The key before may have taken it already.
      const rows = (await ctx.db
        .select()
        .from(table)
        .where(
          and(inArray(table.id, unseen), inArray(column, ids)),
        )) as Row<Entity>[];
      if (!rows.length) return;
      if (target) {
        for (const row of rows)
          await audit.update(kind, row, {
            projectId: target.id,
            ...(kind === "task" && {
              side:
                target.tier === "produkt"
                  ? ((row as Row<"task">).side ?? "produkt")
                  : null,
            }),
          } as object);
        return;
      }
      if (column.notNull) {
        for (const row of rows) await audit.remove(kind, row);
        return;
      }
      const values = {
        [field]: null,
        ...(kind === "routine_run" && { skipped: "reverted" }),
      };
      const list = rows.map(({ id }) => String(id));
      // Who cannot read which of them. Other agents see what their person sees.
      const hidden = async (db: Db) =>
        resultRows<{ row: string }>(
          await db.execute(sql`select x || ' ' || a.id as row from actor a cross join lateral
              unnest(acl.out_of_sight(a.id, ${getTableName(table)}, ${`{${list.join(",")}}`}::text[])) x
              where a.kind = 'human' or acl.own_set(a.id)`),
        ).map(({ row }) => row);
      const before = await hidden(ctx.db);
      let after = new Set<string>();
      // Only tried: the database would note the ones that open (rights.ts).
      await ctx.db
        .transaction(async (tx) => {
          await tx.update(table).set(values).where(inArray(table.id, list));
          after = new Set(await hidden(tx));
          throw takenBack;
        })
        .catch((error) => {
          if (error !== takenBack) throw error;
        });
      const opened = new Set(
        before.filter((row) => !after.has(row)).map((row) => row.split(" ")[0]),
      );
      for (const row of rows) {
        const id = String(row.id);
        if (!opened.has(id)) await audit.update(kind, row, values as object);
        else if (removable.has(kind)) {
          if (kind === "portfolio_suggestion")
            for (const card of await ctx.db.query.inboxItem.findMany({
              where: eq(s.inboxItem.portfolioSuggestionId, id),
            }))
              await audit.remove("inbox_item", card);
          await audit.remove(kind, row);
        } else conflict(stillNamed);
      }
    });
  }
  await asServer(ctx.db, async () => {
    const entry = await audit.flush("Moved what else named a deleted record.");
    // A row can be hidden because it names a project that is gone. No project
    // is left to hide the entry then: only who sees everything reads it.
    if (entry)
      await ctx.db.execute(
        sql`update event set acl_projects = acl_projects || ${unknown}::uuid where id = ${entry.id}`,
      );
  });
}

/** Whether anything is hidden from who runs this step (identity.ts). */
async function isLimited(db: Db) {
  const [row] = resultRows<{ limited: boolean }>(
    await db.execute(
      sql`select current_setting('role') = ${memberRole} and coalesce(current_setting('zack.hidden', true), '') not in ('', '{}') as limited`,
    ),
  );
  return row?.limited === true;
}
