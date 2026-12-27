import { useQuery } from "@tanstack/react-query";
import { useCallback } from "react";
import { op } from "../lib/api";
import { type TaskCard, taskId } from "./model";

type Row = Pick<TaskCard, "num" | "title" | "key">;
type Index = { byId: Record<string, Row>; keys: Record<number, string> };

// Number-only references share history's reader-scoped index. Keep it under
// "op" for the same live invalidation as task moves and permission changes.
export const taskIndexQuery = {
  queryKey: ["op", "task.index"],
  queryFn: async () => {
    const index: Index = { byId: {}, keys: {} };
    const limit = 500;
    for (let offset = 0; ; offset += limit) {
      const rows = await op("task.list", {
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
      });
      for (const { id, num, title, key } of rows) {
        index.byId[id] = { num, title, key };
        if (key) index.keys[num] = key;
      }
      if (rows.length < limit) return index;
    }
  },
};

export function useTaskKeyLookup(enabled = true) {
  const query = useQuery({ ...taskIndexQuery, enabled });
  const keys = !query.error && enabled ? query.data?.keys : undefined;
  return useCallback((num: number) => keys?.[num] ?? taskId(num), [keys]);
}
