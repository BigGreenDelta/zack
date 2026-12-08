import type { OpInput } from "@zack/core";
import { useSyncExternalStore } from "react";
import { useShortcut } from "../keyboard/registry";
import { errorText, op } from "../lib/api";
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

/** Reverts the events one call produced (`opWithEvents`), newest first. */
export async function revertEvents(ids: string[]) {
  for (const id of [...ids].reverse()) await op("history.revert", { id });
}

const UNDO_MS = 6000;

/*
 * The page-level undo lives here, not in the component that offered it: the
 * row that offered "Wiederherstellen" is often gone a moment later, and `Z`
 * must still work while the toast is visible. <UndoShortcut> in the shell
 * binds the key. Task actions have their own stack (`useTaskActions`).
 */
let pending: (() => Promise<unknown>) | null = null;
let toastId: string | number | undefined;
let timer: ReturnType<typeof setTimeout> | undefined;
const listeners = new Set<() => void>();
const setPending = (next: typeof pending) => {
  pending = next;
  for (const listener of listeners) listener();
};

async function runUndo(undo: () => Promise<unknown>) {
  clearTimeout(timer);
  setPending(null);
  if (toastId !== undefined) toast.dismiss(toastId);
  try {
    await undo();
    toast("Rückgängig gemacht.");
  } catch (error) {
    toast.error(errorText(error));
  }
}

/** Shows an undo toast; `Z` does the same for as long as it is visible. */
export function offerUndo(message: string, undo: () => Promise<unknown>) {
  clearTimeout(timer);
  setPending(undo);
  toastId = undoToast(message, () => void runUndo(undo));
  timer = setTimeout(() => setPending(null), UNDO_MS);
}

/** Kept for callers that think in hooks; the offer is global. */
export function useUndo() {
  return offerUndo;
}

/** Binds `Z` to the offered undo while there is one. Mounted once, in the shell. */
export function UndoShortcut() {
  const current = useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => pending,
    () => null,
  );
  useShortcut("undo", () => current && void runUndo(current), {
    scope: ["app", "panel"],
    enabled: current !== null,
  });
  return null;
}
