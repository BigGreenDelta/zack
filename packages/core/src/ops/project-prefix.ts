import { eq, inArray, sql } from "drizzle-orm";
import { z } from "zod";
import { type Db, resultRows } from "../db/index.ts";
import { projectPrefix } from "../db/schema-ours.ts";
import { conflict, validation } from "../errors.ts";
import { defineOp, type RunContext } from "./define.ts";
import type { Deletion } from "./deletion.ts";
import { getProject, projectRef } from "./fields.ts";

export const prefixInput = z
  .string()
  .regex(
    /^[A-Za-z][A-Za-z0-9]{1,9}$/,
    "Use 2 to 10 letters or digits, starting with a letter.",
  )
  .toUpperCase()
  .nullable()
  .optional();

export const prefixColumns = {
  prefix: sql<
    string | null
  >`(select f.prefix from ours_project_prefix f where f.project_id = "project".id)`,
  effectivePrefix: sql<
    string | null
  >`(select f.prefix from ours_project_prefix f where f.project_id = ours_prefix_owner("project".id))`,
};

async function available(db: Db, value: string, projectId?: string) {
  const [row] = resultRows<{ free: boolean }>(
    await db.execute(sql`select not ours_claimed(${value}) or
      (${projectId ?? null}::uuid is not null and ours_claimed(${value}, ${projectId ?? null}::uuid)) as free`),
  );
  return row.free;
}

export async function setPrefix(
  ctx: RunContext,
  projectId: string,
  prefix: string | null | undefined,
) {
  if (prefix === undefined) return;
  const [current] = await ctx.db
    .select()
    .from(projectPrefix)
    .where(eq(projectPrefix.projectId, projectId));
  const before = current?.prefix ?? null;
  if (prefix === before) return;
  if (prefix && !(await available(ctx.db, prefix, projectId)))
    conflict("This prefix is taken.");
  if (current && prefix)
    await ctx.audit.update("project_prefix", current, { prefix });
  else if (current) await ctx.audit.remove("project_prefix", current);
  else if (prefix)
    await ctx.audit.insert("project_prefix", { projectId, prefix });
  ctx.audit.annotate("project", projectId, {
    before: { prefix: before },
    after: { prefix },
  });
}

/** Delete after moving/removing tasks, so undo restores the settings first. */
export async function removePrefixes(
  ctx: RunContext,
  plan: Deletion,
  ids: string[],
) {
  plan.remove(
    "project_prefix",
    await ctx.db
      .select()
      .from(projectPrefix)
      .where(inArray(projectPrefix.projectId, ids)),
  );
}

export const previewPrefix = defineOp({
  name: "project.prefix",
  kind: "read",
  mcp: "code-only",
  summary:
    "Suggest a free task prefix or preview a change. Null restores inheritance.",
  input: z.strictObject({
    slug: projectRef.optional(),
    name: z.string().trim().min(1).max(200).optional(),
    prefix: prefixInput,
  }),
  async handler(ctx, { slug, name, prefix }) {
    const existing = slug ? await getProject(ctx, slug) : undefined;
    const title = name ?? existing?.name;
    if (!title) validation("Supply a project name or slug.");
    const word =
      title
        .normalize("NFKD")
        .toUpperCase()
        .match(/[A-Z][A-Z0-9]*/)?.[0] ?? "PR";
    const base = word.slice(0, 4).padEnd(2, "X");
    let suggested = base;
    for (let i = 2; !(await available(ctx.db, suggested, existing?.id)); i++)
      suggested = base + i;
    const proposed = prefix === undefined ? suggested : prefix;
    const free = !proposed || (await available(ctx.db, proposed, existing?.id));
    let changes = 0;
    if (existing) {
      const [row] = resultRows<{ changes: number }>(
        await ctx.db.execute(sql`select count(*)::int as changes from ours_prefix_tasks(${existing.id})
          where (select prefix from ours_project_prefix where project_id = ${existing.id})
            is distinct from ${proposed}::text`),
      );
      changes = row.changes;
    }
    return { suggested, prefix: proposed, available: free, changes };
  },
});
