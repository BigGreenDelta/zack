import { and, eq, inArray, isNull, max, sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import { project } from "../db/schema.ts";
import { chorePick } from "../db/schema-ours.ts";
import { found, validation } from "../errors.ts";

/** Freeze the choice by ID. A replacement with the same slug is a different project. */
export async function requestedScope(
  db: Db,
  slugs: string[] | null | undefined,
  person: string,
) {
  if (slugs === undefined) return { scope: null };
  if (slugs === null) return { scope: [] };
  if (new Set(slugs).size !== slugs.length)
    validation("An agent can appear only once in each scope.");
  const rows = await db
    .select({
      id: project.id,
      slug: project.slug,
      visible:
        process.env.ZACK_ACL === "off"
          ? sql<boolean>`true`
          : sql<boolean>`acl.may(${person},'project',${project.id}::text,1)`,
    })
    .from(project)
    .where(and(inArray(project.slug, slugs), isNull(project.archivedAt)));
  const ids = new Map(rows.map((p) => [p.slug, p.id]));
  const scope = slugs.map((slug) => found(ids.get(slug), "Project"));
  // The card must work even if the person can't see the chosen projects.
  return { scope, visible: rows.every((p) => p.visible) ? scope : undefined };
}

/** Called inside the same serialized write as the switch. Keep any later manual choice. */
export async function appendScope(db: Db, agentId: string, scope: string[]) {
  const [picked] = await db
    .select({ id: chorePick.id })
    .from(chorePick)
    .where(eq(chorePick.agentId, agentId))
    .limit(1);
  if (picked) return;
  const projects = scope.length
    ? await db
        .select({ id: project.id })
        .from(project)
        .where(and(inArray(project.id, scope), isNull(project.archivedAt)))
    : [];
  const remaining = new Set(projects.map((p) => p.id));
  const choices = scope.length
    ? scope.filter((id) => remaining.has(id))
    : [null];
  if (!choices.length) return;
  const [last] = await db
    .select({ position: max(chorePick.position) })
    .from(chorePick);
  await db.insert(chorePick).values(
    choices.map((projectId, i) => ({
      agentId,
      projectId,
      position: (last.position ?? -1) + 1 + i,
    })),
  );
}
