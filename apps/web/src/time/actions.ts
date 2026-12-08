import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpInput, OpName } from "@zack/core";
import { useCallback, useRef, useState } from "react";
import { errorText, opKey, opQuery, opWithEvents } from "../lib/api";
import { toast, undoToast } from "../ui/Toast";
import { defaultZone } from "./model";

export const timerKey = opKey("time.status", {});
export function useTimeSettings() {
  const config = useQuery(opQuery("time.settings", {})).data;
  return { config, zone: config?.timezone ?? defaultZone };
}
const timeScopes = [
  "time.status",
  "time.active",
  "time.list",
  "time.week",
  "time.report",
  "time.audit",
  "time.overview",
  "time.invoices",
  "time.settings",
  "time.preferences",
  "time.favourites",
  "time.holidays",
  "time.absence_list",
  "time.balance",
  "time.budgets",
  "time.suggest_day",
  "client.list",
  "task.get",
  "task.list",
  "history.list",
  "inbox.list",
  "project.get",
  "project.list",
  "actor.list",
] as const;
export function useTimeWrite() {
  const client = useQueryClient();
  const running = useRef(false);
  const [busy, setBusy] = useState(false);
  const refresh = useCallback(() => {
    void client.invalidateQueries({
      predicate: (query) =>
        query.queryKey[0] === "op" &&
        timeScopes.some((name) => query.queryKey[1] === name),
    });
  }, [client]);
  const write = useCallback(
    async <N extends OpName>(
      name: N,
      input: OpInput<N>,
      label?: string,
      patch?: () => () => void,
    ) => {
      if (running.current) return;
      running.current = true;
      setBusy(true);
      let rollback: (() => void) | undefined;
      try {
        if (patch) {
          await client.cancelQueries({
            predicate: (query) =>
              query.queryKey[0] === "op" &&
              String(query.queryKey[1]).startsWith("time."),
          });
          rollback = patch();
        }
        const result = await opWithEvents(name, input);
        if (label && result.events.length)
          undoToast(label, () => {
            void (async () => {
              try {
                for (const id of [...result.events].reverse())
                  await opWithEvents("history.revert", { id });
                toast("Rückgängig gemacht.");
              } catch (error) {
                toast.error(errorText(error));
              } finally {
                refresh();
              }
            })();
          });
        return result.data;
      } catch (error) {
        rollback?.();
        throw error;
      } finally {
        running.current = false;
        setBusy(false);
        refresh();
      }
    },
    [client, refresh],
  );
  return { write, busy };
}
