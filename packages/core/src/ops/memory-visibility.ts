import { type SQL, sql } from "drizzle-orm";
import type { Actor } from "./define.ts";

/**
 * Single visibility seam for shared memory reads.
 *
 * Every read added by the memory programme (search, prime brief, doc.list,
 * doc.get links/backlinks, duplicate detection, upkeep lint/digest, and
 * batch intake matching) routes through this helper so the parallel `privat`
 * branch can plug in its private-area visibility rule in one place.
 */
export type MemoryVisibility = {
  actorId: string;
  canSeeDoc: () => SQL;
  canSeeProject: () => SQL;
  canSeeTask: () => SQL;
};

export function memoryVisibility(actor: Pick<Actor, "id">): MemoryVisibility {
  const allow = () => sql`true`;
  return {
    actorId: actor.id,
    canSeeDoc: allow,
    canSeeProject: allow,
    canSeeTask: allow,
  };
}
