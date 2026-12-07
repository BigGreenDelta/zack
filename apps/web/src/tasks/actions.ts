import { useMutation, useQueryClient } from "@tanstack/react-query";
import type { OpInput, OpName } from "@zack/core";
import { useMemo } from "react";
import { errorText, op, opKey } from "../lib/api";
import { completeTick } from "../settings/sound";
import { useMe } from "../shell/data";
import { toast, undoToast } from "../ui/Toast";
import { type Status, type TaskCard, taskId } from "./model";
import { patchTaskCache, type TaskPatch } from "./queries";

type TaskRef = Pick<TaskCard, "num" | "title"> &
  Partial<Pick<TaskCard, "status" | "weight">>;

type UndoEntry = {
  num: number;
  /** The ops of one action, in the order they ran; undone newest first. */
  ops: OpName[];
  done: Promise<unknown>;
  toastId?: string | number;
};
/** Most recent undoable action last. Shared by every list, the panel and `Z`. */
const undoStack: UndoEntry[] = [];

/** One more op that belongs to the same action. */
export type ChainStep = {
  [N in OpName]: { name: N; input: OpInput<N> };
}[OpName];

type Run = <N extends OpName>(args: {
  task: TaskRef;
  name: N;
  input: OpInput<N>;
  patch?: TaskPatch;
  /** Toast text; when set, the action can be undone with Z. */
  undoLabel?: string;
  /** The caller shows the error next to its field; no error toast. */
  inline?: boolean;
  /** Ops that run after the first and are undone together with it. */
  chain?: ChainStep[];
}) => Promise<unknown>;

/**
 * Every write on a task, with optimistic cache updates, error rollback,
 * an undo toast and `undo()` (also bound to `Z`) through `history.revert`.
 */
export function useTaskActions() {
  const client = useQueryClient();
  const me = useMe();
  const mutation = useMutation({
    mutationFn: ({ name, input }: { name: OpName; input: unknown }) =>
      op(name, input as never),
  });
  const { mutateAsync } = mutation;

  return useMemo(() => {
    const refresh = (num: number) => {
      void client.invalidateQueries({ queryKey: opKey("task.list") });
      void client.invalidateQueries({ queryKey: opKey("project.list") });
      void client.invalidateQueries({
        queryKey: opKey("task.get", { id: num }),
      });
      void client.invalidateQueries({ queryKey: opKey("inbox.list") });
      void client.invalidateQueries({ queryKey: opKey("history.list") });
      void client.invalidateQueries({ queryKey: opKey("comment.list") });
    };

    const undoEntry = async (entry: UndoEntry) => {
      const index = undoStack.indexOf(entry);
      if (index >= 0) undoStack.splice(index, 1);
      if (entry.toastId !== undefined) toast.dismiss(entry.toastId);
      if (!(await entry.done.then(() => true).catch(() => false))) return;
      try {
        const events = await op("history.list", {
          task: entry.num,
          actor: me.handle,
          limit: 20,
        });
        // Newest first: match each op of the action to its own event.
        const targets: string[] = [];
        let from = 0;
        for (const name of [...entry.ops].reverse()) {
          const index = events.findIndex((e, i) => i >= from && e.op === name);
          if (index < 0) continue;
          targets.push(events[index].id);
          from = index + 1;
        }
        if (!targets.length) {
          toast("Nichts mehr rückgängig zu machen.");
          return;
        }
        for (const id of targets)
          await mutateAsync({ name: "history.revert", input: { id } });
        toast("Rückgängig gemacht.");
      } catch (error) {
        toast.error(errorText(error));
      } finally {
        refresh(entry.num);
      }
    };

    const run: Run = async ({
      task,
      name,
      input,
      patch,
      undoLabel,
      inline,
      chain = [],
    }) => {
      await client.cancelQueries({ queryKey: opKey("task.list") });
      const restore = patch
        ? patchTaskCache(client, task.num, patch, me.handle)
        : () => {};
      const done = mutateAsync({ name, input }).then(async (result) => {
        for (const step of chain) await mutateAsync(step);
        return result;
      });
      if (undoLabel) {
        const entry: UndoEntry = {
          num: task.num,
          ops: [name, ...chain.map((step) => step.name)],
          done,
        };
        undoStack.push(entry);
        entry.toastId = undoToast(
          `${undoLabel} · ${taskId(task.num)}`,
          () => void undoEntry(entry),
        );
      }
      try {
        return await done;
      } catch (error) {
        restore();
        if (!inline) toast.error(errorText(error));
        throw error;
      } finally {
        refresh(task.num);
      }
    };
    const quiet = (promise: Promise<unknown>) => promise.catch(() => undefined);

    const setStatus = (task: TaskRef, status: Status, label: string) => {
      const next =
        status === "done" && task.weight === "big" ? "review" : status;
      return quiet(
        run({
          task,
          name: "task.status",
          input: { id: task.num, status },
          patch: { status: next },
          undoLabel: next === "review" ? "Zur Freigabe geschickt" : label,
        }),
      );
    };

    return {
      run,
      setStatus,
      complete: (task: TaskRef) => {
        completeTick();
        return setStatus(task, "done", "Erledigt");
      },
      /** Starts a task, or puts a started one back to open. */
      toggleStart: (task: TaskRef) =>
        task.status === "doing"
          ? setStatus(task, "todo", "Pausiert")
          : setStatus(task, "doing", "Gestartet"),
      toBacklog: (task: TaskRef) =>
        setStatus(task, "backlog", "In den Backlog"),
      toTrash: (task: TaskRef) => setStatus(task, "trash", "In den Papierkorb"),
      approve: (task: TaskRef) =>
        quiet(
          run({
            task,
            name: "task.approve",
            input: { id: task.num },
            patch: { status: task.status === "draft" ? "todo" : "done" },
            undoLabel: "Freigegeben",
          }),
        ),
      reject: (task: TaskRef, reason?: string) =>
        quiet(
          run({
            task,
            name: "task.reject",
            input: { id: task.num, reason },
            patch: { status: task.status === "draft" ? "trash" : "todo" },
            undoLabel: task.status === "draft" ? "Verworfen" : "Zurückgegeben",
          }),
        ),
      assign: (task: TaskRef, assignee: string | null) =>
        quiet(
          run({
            task,
            name: "task.assign",
            input: { id: task.num, assignee },
            patch: { assignee },
            undoLabel: assignee
              ? `Zugewiesen an @${assignee}`
              : "Zuweisung entfernt",
          }),
        ),
      /** Edits fields. Rejects with the server error so editors can show it inline. */
      update: (
        task: TaskRef,
        fields: Omit<OpInput<"task.update">, "id">,
        { undoLabel, inline }: { undoLabel?: string; inline?: boolean } = {},
      ) =>
        run({
          task,
          name: "task.update",
          input: { id: task.num, ...fields },
          patch: {
            ...fields,
            ...(fields.options !== undefined ? { answer: null } : {}),
          },
          undoLabel,
          inline,
        }),
      block: (task: TaskRef, text: string) =>
        run({
          task,
          name: "task.block",
          input: { id: task.num, text },
          patch: { blocker: text },
          undoLabel: "Blocker gesetzt",
          inline: true,
        }),
      unblock: (task: TaskRef) =>
        quiet(
          run({
            task,
            name: "task.unblock",
            input: { id: task.num },
            patch: { blocker: null },
            undoLabel: "Blocker aufgehoben",
          }),
        ),
      answer: (task: TaskRef, answer: string) =>
        quiet(
          run({
            task,
            name: "task.answer",
            input: { id: task.num, answer },
            patch: { answer },
            undoLabel: "Beantwortet",
          }),
        ),
      /** Reverts the most recent undoable action. */
      undo: () => {
        const entry = undoStack.at(-1);
        if (entry) void undoEntry(entry);
        else toast("Nichts zum Rückgängigmachen.");
      },
    };
  }, [client, me.handle, mutateAsync]);
}

export type TaskActions = ReturnType<typeof useTaskActions>;
