import { sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import { file } from "../db/schema.ts";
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

/**
 * For the query that reads a file: whether it is only in a draft that is closed
 * to this request. No rule of the database asks the owner's agents anything,
 * and none knows how a caller signed in. `mayRead` is the test for the text
 * (`mayReadDrafts`): a sign-in it refuses opens no such file but its own upload.
 */
export const onlyInClosedDraft = (who: string, mayRead: boolean) =>
  process.env.ZACK_ACL === "off"
    ? sql<boolean>`false`
    : sql<boolean>`${file.createdBy} is distinct from ${who}::uuid and ${
        mayRead
          ? sql`acl.file_draft_closed(${file.id}, ${who}::uuid)`
          : sql`acl.file_only_drafted(${file.id})`
      }`;
