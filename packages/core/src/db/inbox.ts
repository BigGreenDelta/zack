import { and, isNull, ne, notInArray, or } from "drizzle-orm";
import * as s from "./schema.ts";

// A revert can reopen the inbox row without changing its task or suggestion.
export function visibleInboxItems() {
  return and(
    or(isNull(s.task.id), notInArray(s.task.status, ["trash", "done"])),
    or(ne(s.inboxItem.kind, "suggestion"), isNull(s.comment.resolvedAt)),
  );
}
