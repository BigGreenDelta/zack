import { sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import { everyoneId } from "../db/schema-ours.ts";
import type { Actor } from "../ops/define.ts";
import { asServer } from "./identity.ts";

export const levelNames = ["none", "view", "edit", "admin"] as const;
export type Level = (typeof levelNames)[number];

const off = () => process.env.ZACK_ACL === "off";

/** What this caller may do in each project, for screens and agents. */
export async function levelsOf(db: Db, actor: Pick<Actor, "id">) {
  const rows = off()
    ? []
    : resultRows<{ id: string; level: number }>(
        await asServer(db, () =>
          db.execute(
            sql`select project_id as id, level from acl.levels(${actor.id}::uuid)`,
          ),
        ),
      );
  const levels = new Map(rows.map(({ id, level }) => [id, levelNames[level]]));
  return (id: string): Level => (off() ? "admin" : (levels.get(id) ?? "none"));
}

/** The groups whose levels count in a project, and whose settings those are. */
export async function settingsOf(db: Db, project: string) {
  return resultRows<{
    id: string;
    name: string;
    level: Level;
    at: string;
    everyone: boolean;
  }>(
    await db.execute(
      sql`select g.id, g.name, r.level, r.project_id as at, g.id = ${everyoneId} as everyone
        from acl.ruled() u join ours_group_project r on r.project_id = u.at join ours_group g on g.id = r.group_id
        where u.project_id = ${project} order by everyone desc, g.created_at, g.name`,
    ),
  );
}

/**
 * One line for whoever makes a project or changes who sees it: a new one is
 * hidden, and nobody should take it for shared.
 */
export async function whoSees(db: Db, project: string) {
  if (off())
    return "Everyone sees this project: hidden projects are switched off on this server.";
  const groups = (await asServer(db, () => settingsOf(db, project))).filter(
    ({ level }) => level !== "none",
  );
  if (!groups.length)
    return "Only the workspace owner sees this project. To share it, the owner gives a group or Everyone a level in it.";
  return `The workspace owner sees this project, and: ${groups
    .map(({ name, level }) => `${name} (${level})`)
    .join(", ")}.`;
}
