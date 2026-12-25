import { sql } from "drizzle-orm";
import type { ExtractionResult } from "../ai/index.ts";
import { type Db, resultRows } from "../db/index.ts";
import { OpError } from "../errors.ts";

/**
 * What a model finds in a source quotes it. From a source of a closed project,
 * or of an agent with projects of its own, everything it makes goes to that
 * project, whatever the model proposes. Undefined: the source is open.
 */
export async function homeOf(
  db: Db,
  who: string,
  projectId: string | null,
): Promise<string | undefined> {
  if (process.env.ZACK_ACL === "off" || !projectId) return undefined;
  const [row] = resultRows<{ home: boolean }>(
    await db.execute(
      sql`select exists (select acl.in_project(${projectId}::uuid)) or acl.own_set(${who}::uuid) as home`,
    ),
  );
  return row?.home ? projectId : undefined;
}

export function keepHome(
  result: ExtractionResult,
  project: { slug: string } | undefined,
): ExtractionResult {
  if (!project)
    throw new OpError("conflict", "The project of this source is archived.");
  const { slug } = project;
  return {
    ...result,
    tasks: result.tasks.map((task) => ({ ...task, project: slug })),
    timeline: result.timeline.map((entry) => ({ ...entry, project: slug })),
    wins: result.wins?.map((win) => ({ ...win, project: slug })),
    projectStatuses: result.projectStatuses?.filter(
      (status) => status.project === slug,
    ),
  };
}
