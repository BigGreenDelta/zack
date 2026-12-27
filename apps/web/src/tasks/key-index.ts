import { useQuery } from "@tanstack/react-query";
import { useCallback } from "react";
import { op } from "../lib/api";
import { type TaskCard, taskId } from "./model";

type Row = Pick<TaskCard, "num" | "title" | "key">;
type Index = { byId: Record<string, Row>; byNum: Record<number, Row> };

// Number-only references share history's reader-scoped index. Keep it under
// "op" for the same live invalidation as task moves and permission changes.
export const taskIndexQuery = {
  queryKey: ["op", "task.index"],
  queryFn: async ({ signal }: { signal: AbortSignal }) => {
    const index: Index = { byId: {}, byNum: {} };
    const limit = 500;
    for (let offset = 0; ; offset += limit) {
      signal.throwIfAborted();
      const rows = await op(
        "task.list",
        {
          statuses: [
            "draft",
            "backlog",
            "todo",
            "doing",
            "review",
            "done",
            "trash",
          ],
          limit,
          offset,
        },
        signal,
      );
      for (const { id, num, title, key } of rows) {
        index.byId[id] = { num, title, key };
        index.byNum[num] = index.byId[id];
      }
      if (rows.length < limit) return index;
    }
  },
};

export function useTaskKeyLookup(enabled = true) {
  const query = useQuery({ ...taskIndexQuery, enabled });
  const keys = !query.error && enabled ? query.data?.byNum : undefined;
  return useCallback((num: number) => taskId(keys?.[num] ?? num), [keys]);
}
