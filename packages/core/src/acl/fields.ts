import { type SQL, sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import { OpError } from "../errors.ts";
import { asServer } from "./identity.ts";

/**
 * A task keeps the values of a project it has left, so a value can belong to a
 * task or a field its caller does not see. A step that would delete such a
 * value, or leave it without its choice, is refused: done silently it could
 * not be undone, and its history entry would tell of it.
 * `which` is a condition on `ours_task_field_value v`.
 */
export async function refuseHiddenValues(db: Db, which: SQL) {
  if (process.env.ZACK_ACL === "off") return;
  const [row] = resultRows<{ found: boolean }>(
    await asServer(db, () =>
      db.execute(sql`select case when coalesce(current_setting('zack.hidden', true), '') in ('', '{}') then false
        else exists (select 1 from ours_task_field_value v where ${which}
          and v.id in (select acl.below_ours_task_field_value(1))) end as found`),
    ),
  );
  if (row?.found)
    throw new OpError(
      "conflict",
      "This would change values of custom fields where you cannot see them.",
      "Ask a workspace owner to do it.",
    );
}
