import type { Db } from "../src/db/index.ts";
import { schema } from "../src/index.ts";

/** Gives an agent a token it last used at `at`: one that comes by and works. */
export async function comesBy(db: Db, agentId: string, at: Date) {
  const id = crypto.randomUUID();
  await db.insert(schema.apiToken).values({
    actorId: agentId,
    name: "Test",
    prefix: id,
    tokenHash: id,
    lastUsedAt: at.toISOString(),
  });
}
