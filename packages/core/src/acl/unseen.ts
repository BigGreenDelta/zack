import {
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
import { asServer } from "./identity.ts";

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
  project: [["idea", s.idea, "promotedProjectId"]],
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
 */
export async function detachUnseen(
  ctx: Pick<RunContext, "db" | "audit">,
  entity: Entity,
  ids: string[],
) {
  if (!ids.length || !naming[entity]) return;
  const audit = ctx.audit.sibling(true);
  for (const [kind, table, field] of naming[entity]) {
    const column = getTableColumns(table)[field] as AnyPgColumn;
    const find = async () =>
      (await ctx.db
        .select()
        .from(table)
        .where(inArray(column, ids))) as Row<Entity>[];
    const seen = new Set((await find()).map(({ id }) => id));
    await asServer(ctx.db, async () => {
      const rows = (await find()).filter(({ id }) => !seen.has(id));
      if (!rows.length) return;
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
        } else conflict("Other records depend on this change.");
      }
    });
  }
  await asServer(ctx.db, () =>
    audit.flush("Moved what else named a deleted record."),
  );
}
