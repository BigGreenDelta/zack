import { sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import { OpError } from "../errors.ts";
import { asServer } from "./identity.ts";

/**
 * Who deletes a file reads its uses with their own rights. One in a project
 * they lost, or in any place the author's check does not look at, counts too.
 */
export async function refuseHiddenUse(db: Db, fileId: string) {
  if (process.env.ZACK_ACL === "off") return;
  const [row] = resultRows<{ used: boolean }>(
    await asServer(db, () =>
      db.execute(sql`select acl.file_used(${fileId}::uuid) as used`),
    ),
  );
  if (row?.used)
    throw new OpError(
      "conflict",
      "This attachment is still used where you cannot see it.",
      "Ask a workspace owner to remove it.",
    );
}
