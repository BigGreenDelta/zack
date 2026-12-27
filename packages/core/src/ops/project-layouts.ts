import { and, count, eq, inArray, isNull, ne, or, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { project, task } from "../db/schema.ts";
import {
  projectGrouping,
  taskField,
  taskFieldValue,
} from "../db/schema-ours.ts";
import type { OpContext } from "./define.ts";
import { memoryVisibility } from "./memory-visibility.ts";

type Progress = { choice: string | null; done: number; total: number };
type Layout = {
  grouping?: { fieldId: string; progress: Progress[] };
  hasSales?: boolean;
};

/** Project-wide counts stay independent of filters and task.list's page limit.
 * Run both reads under the same visibility rules as task.list. */
export async function projectLayouts(
  ctx: OpContext,
  rows: Pick<
    typeof project.$inferSelect,
    "id" | "tier" | "parentId" | "archivedAt"
  >[],
) {
  const layouts = new Map<string, Layout>();
  if (
    !rows.length ||
    ctx.actor.kind !== "human" ||
    (ctx.via !== "ui" && !ctx.app)
  )
    return layouts;
  const visible = memoryVisibility(ctx.actor).canSeeTask();
  const products = rows.filter((row) => row.tier === "produkt");
  if (products.length) {
    const sales = await ctx.db
      .selectDistinct({ id: task.projectId })
      .from(task)
      .where(
        and(
          visible,
          inArray(
            task.projectId,
            products.map((row) => row.id),
          ),
          eq(task.side, "sales"),
          ne(task.status, "trash"),
        ),
      );
    const ids = new Set(sales.map((row) => row.id));
    for (const row of products) {
      if (!ids.has(row.id)) continue;
      layouts.set(row.id, { hasSales: true });
      if (row.parentId && !row.archivedAt)
        layouts.set(row.parentId, { hasSales: true });
    }
  }

  // A child may have a choice field of the same name, or none at all.
  const own = alias(taskField, "own_choice");
  const groups = await ctx.db
    .select({
      id: projectGrouping.projectId,
      fieldId: projectGrouping.fieldId,
      choice: taskFieldValue.value,
      total: count(task.id),
      done: sql<number>`count(*) filter (where ${task.status} = 'done')`.mapWith(
        Number,
      ),
    })
    .from(projectGrouping)
    .innerJoin(
      taskField,
      and(
        eq(taskField.id, projectGrouping.fieldId),
        isNull(taskField.archivedAt),
      ),
    )
    .innerJoin(
      project,
      or(
        eq(project.id, projectGrouping.projectId),
        and(
          eq(project.parentId, projectGrouping.projectId),
          isNull(project.archivedAt),
        ),
      ),
    )
    .leftJoin(
      own,
      and(
        eq(own.projectId, project.id),
        eq(own.kind, "choice"),
        isNull(own.archivedAt),
        sql`lower(${own.name}) = lower(${taskField.name})`,
      ),
    )
    .leftJoin(
      task,
      and(eq(task.projectId, project.id), visible, ne(task.status, "trash")),
    )
    .leftJoin(
      taskFieldValue,
      and(
        eq(taskFieldValue.taskId, task.id),
        eq(taskFieldValue.fieldId, own.id),
      ),
    )
    .where(
      inArray(
        projectGrouping.projectId,
        rows.map((row) => row.id),
      ),
    )
    .groupBy(
      projectGrouping.projectId,
      projectGrouping.fieldId,
      taskFieldValue.value,
    );
  for (const { id, fieldId, ...progress } of groups) {
    const layout = layouts.get(id) ?? {};
    layout.grouping ??= { fieldId, progress: [] };
    if (progress.total) layout.grouping.progress.push(progress);
    layouts.set(id, layout);
  }
  return layouts;
}
