import type { OpInput } from "@zack/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { useShortcut } from "../keyboard/registry";
import { ApiError, errorText, op } from "../lib/api";
import { toast, undoToast } from "../ui/Toast";

/**
 * Reverts the newest event matching `filter` and `opName` through
 * `history.revert`. Used to undo writes that have no inverse operation
 * (removing a timeline entry, archiving a project).
 */
export async function revertLatest(
  filter: OpInput<"history.list">,
  opName: string,
) {
  const events = await op("history.list", { ...filter, limit: 20 });
  const event = events.find((e) => e.op === opName);
  if (!event) throw new Error("Nichts mehr rückgängig zu machen.");
  return op("history.revert", { id: event.id });
}

/** The server's revert conflicts, in German. */
export function revertError(error: unknown) {
  if (error instanceof ApiError) {
    if (error.message.startsWith("This record changed after the event"))
      return "Das wurde danach noch einmal geändert. Erst die neueren Änderungen rückgängig machen.";
    if (error.message.startsWith("This event has already been reverted"))
      return "Das ist schon rückgängig gemacht.";
    if (error.message.startsWith("Agents may only revert"))
      return "Agents dürfen nur Änderungen von Agents rückgängig machen.";
  }
  return errorText(error);
}

const UNDO_MS = 6000;

/**
 * Offers an undo toast for a page-level action and binds `Z` to it while the
 * toast is visible. Task actions have their own stack (`useTaskActions`).
 */
export function useUndo() {
  const [pending, setPending] = useState<(() => Promise<unknown>) | null>(null);
  const toastId = useRef<string | number | undefined>(undefined);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);

  const run = useCallback(async (undo: () => Promise<unknown>) => {
    clearTimeout(timer.current);
    setPending(null);
    if (toastId.current !== undefined) toast.dismiss(toastId.current);
    try {
      await undo();
      toast("Rückgängig gemacht.");
    } catch (error) {
      toast.error(
        error instanceof Error && !(error instanceof ApiError)
          ? error.message
          : errorText(error),
      );
    }
  }, []);

  const offer = useCallback(
    (message: string, undo: () => Promise<unknown>) => {
      clearTimeout(timer.current);
      setPending(() => undo);
      toastId.current = undoToast(message, () => void run(undo));
      timer.current = setTimeout(() => setPending(null), UNDO_MS);
    },
    [run],
  );

  useShortcut("undo", () => pending && void run(pending), {
    scope: ["app", "panel"],
    enabled: pending !== null,
  });
  return offer;
}
