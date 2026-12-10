import {
  createContext,
  type MouseEvent,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import { useT } from "../i18n";
import { pass, useActiveScope, useShortcut } from "../keyboard/registry";
import { bindTaskCopy } from "../keyboard/shortcuts";
import { useMe, useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { Dialog } from "../ui/Dialog";
import { Menu, type MenuEntry } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { type ChainStep, useTaskActions } from "./actions";
import type { Side, TaskCard } from "./model";
import { PickerCommand } from "./pickers";
import { emptySelection, selectTask } from "./selection";
import { TaskRowMenu } from "./TaskRowMenu";

type Field = "plan" | "assignee" | "side" | "project";

type SelectionCommand = Exclude<MenuEntry, "separator"> & {
  alias?: "task.drop";
};

export function useTaskSelection(
  rows: TaskCard[],
  cursor: number | null,
  focus: (id: number) => void,
  keyboard = true,
  listKey = "list",
) {
  const t = useT();
  const openTask = useOpenTask();
  const actions = useTaskActions();
  const scope = useActiveScope();
  const me = useMe();
  const projects = useProjects();
  const storageKey =
    typeof window === "undefined"
      ? ""
      : `task-selection:${me.id}:${location.pathname}:${listKey}`;
  const [selection, set] = useState(emptySelection);
  const loaded = useRef("");
  useEffect(() => {
    if (loaded.current === storageKey || !rows.length) return;
    loaded.current = storageKey;
    try {
      const raw = sessionStorage.getItem(storageKey);
      if (!raw) {
        set(emptySelection);
        return;
      }
      const saved = JSON.parse(raw);
      const visible = new Set(rows.map((task) => task.num));
      set({
        anchor: visible.has(saved.anchor) ? saved.anchor : null,
        ids: Array.isArray(saved.ids)
          ? saved.ids.filter((id: number) => visible.has(id))
          : [],
      });
    } catch {
      set(emptySelection);
    }
  }, [rows, storageKey]);
  const change = (next: typeof selection) => {
    set(next);
    try {
      if (next.ids.length)
        sessionStorage.setItem(storageKey, JSON.stringify(next));
      else sessionStorage.removeItem(storageKey);
    } catch {
      /* Storage may be disabled. */
    }
  };
  const [rowMenu, setRowMenu] = useState<{
    id: number;
    x: number;
    y: number;
  } | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [picker, setPicker] = useState<{
    field: Field;
    tasks: TaskCard[];
  } | null>(null);
  const order = rows.map((task) => task.num);
  const ids = new Set(selection.ids);
  const selected = rows.filter((task) => ids.has(task.num));
  useEffect(() => {
    if (
      loaded.current === storageKey &&
      selected.length !== selection.ids.length
    )
      change({ ...selection, ids: selected.map((task) => task.num) });
  });
  useEffect(() => {
    const copy = selected.length
      ? selected
      : rows.filter((task) => task.num === cursor);
    if (keyboard && scope === "app" && copy.length)
      return bindTaskCopy(copy, () => toast(t("webWiki.kopiert")));
  }, [keyboard, scope, selected, cursor, rows, t]);
  const clear = () => {
    setMenuOpen(false);
    change(emptySelection);
  };
  const extend = (delta: number) => {
    if (!rows.length) return pass;
    const start = order.indexOf(cursor ?? order[0]);
    const next = order[Math.max(0, Math.min(order.length - 1, start + delta))];
    change(
      selectTask(
        { ...selection, anchor: selection.anchor ?? cursor ?? order[0] },
        order,
        next,
        "range",
      ),
    );
    focus(next);
  };
  const enabled = { enabled: keyboard && rows.length > 0 };
  // Let the browser deliver the writable Copy event to bindTaskCopy.
  useShortcut("list.copySelection", () => pass, enabled);
  useShortcut("list.extendDown", () => extend(1), enabled);
  useShortcut("list.extendUp", () => extend(-1), enabled);
  useShortcut(
    "list.selectAll",
    () => {
      const id = cursor ?? order[0];
      change(selectTask(selection, order, id, "all"));
      focus(id);
    },
    enabled,
  );
  useShortcut("close", clear, {
    enabled: keyboard && !menuOpen && !rowMenu && !!selected.length,
  });
  const apply = (tasks: TaskCard[], step: (task: TaskCard) => ChainStep) =>
    actions.batch(
      tasks.map((task) => ({ num: task.num, step: () => step(task) })),
    );
  const status = (value: "done" | "trash" | "backlog" | "doing" | "todo") =>
    apply(selected, (task) =>
      value === "done" && task.status === "review"
        ? { name: "task.approve", input: { id: task.num } }
        : { name: "task.status", input: { id: task.num, status: value } },
    );
  const recovery =
    selected.length > 0 && selected.every((task) => task.status === "trash");
  const restore = (value: "backlog" | "todo") =>
    apply(selected, (task) => ({
      name: "task.restore",
      input: { id: task.num, status: value },
    }));
  const field = (field: Field) => setPicker({ field, tasks: selected });
  const product = (task: TaskCard) =>
    task.project && projects.bySlug.get(task.project)?.tier === "produkt";
  const entries: SelectionCommand[] = recovery
    ? [
        {
          label: t("webViews.restore"),
          shortcut: "task.backlog",
          onSelect: () => restore("backlog"),
        },
        {
          label: t("webViews.toToday"),
          shortcut: "task.today",
          onSelect: () => restore("todo"),
        },
      ]
    : [
        {
          label: t("labels.statusDone"),
          shortcut: "task.done",
          onSelect: () => status("done"),
        },
        {
          label: t("webTasks.start"),
          shortcut: "task.start",
          onSelect: () => status("doing"),
        },
        {
          label: t("labels.statusTodo"),
          shortcut: "task.today",
          onSelect: () => status("todo"),
        },
        {
          label: t("webTasks.toBacklog"),
          shortcut: "task.backlog",
          onSelect: () => status("backlog"),
        },
        {
          label: t("webTasks.planDay"),
          shortcut: "task.plan",
          disabled: !selected.some((task) =>
            ["todo", "doing", "backlog"].includes(task.status),
          ),
          onSelect: () => field("plan"),
        },
        {
          label: t("webTasks.assignEllipsis"),
          shortcut: "task.assign",
          onSelect: () => field("assignee"),
        },
        {
          label: t("capture.chooseProject"),
          shortcut: "task.project",
          onSelect: () => field("project"),
        },
        {
          label: t("capture.chooseSide"),
          disabled: !selected.some(product),
          onSelect: () => field("side"),
        },
        {
          label: t("webTasks.toTrash"),
          shortcut: "list.deleteSelection",
          alias: selected.every((task) => task.status === "backlog")
            ? "task.drop"
            : undefined,
          onSelect: () => status("trash"),
        },
      ];
  const menuEntries = entries.filter((entry) => !entry.disabled);
  const bind = (id: Exclude<MenuEntry, "separator">["shortcut"]) => {
    const entry = entries.find(
      (entry) => entry.shortcut === id || entry.alias === id,
    );
    return () => {
      if (entry && !entry.disabled) entry.onSelect();
    };
  };
  const batchKeys = { enabled: keyboard && !!selected.length };
  useShortcut("task.done", bind("task.done"), batchKeys);
  useShortcut("task.start", bind("task.start"), batchKeys);
  useShortcut("task.today", bind("task.today"), batchKeys);
  useShortcut("task.backlog", bind("task.backlog"), batchKeys);
  useShortcut("task.plan", bind("task.plan"), batchKeys);
  useShortcut("task.assign", bind("task.assign"), batchKeys);
  useShortcut("task.project", bind("task.project"), batchKeys);
  useShortcut("task.drop", bind("task.drop"), batchKeys);
  useShortcut(
    "list.deleteSelection",
    () => {
      if (selected.length) return bind("list.deleteSelection")();
      const task = rows.find((row) => row.num === cursor);
      if (!task || task.status === "trash") return pass;
      return actions.setStatus(task, "trash", t("webTasks.toTrash"));
    },
    { enabled: keyboard },
  );
  const contextTask = rowMenu && rows.find((task) => task.num === rowMenu.id);
  function click(event: MouseEvent, id: number) {
    if (event.altKey || event.button !== 0) return false;
    const gesture = event.shiftKey
      ? "range"
      : event.ctrlKey || event.metaKey
        ? "toggle"
        : "open";
    change(
      selectTask(
        { ...selection, anchor: selection.anchor ?? cursor ?? id },
        order,
        id,
        gesture,
      ),
    );
    if (gesture === "open") return false;
    event.preventDefault();
    focus(id);
    return true;
  }
  return {
    ids,
    selected,
    click,
    entries: menuEntries,
    contextMenu(event: MouseEvent, id: number) {
      event.preventDefault();
      focus(id);
      setRowMenu({ id, x: event.clientX, y: event.clientY });
    },
    bar: (
      <>
        {rowMenu && contextTask && (
          <TaskRowMenu
            key={contextTask.num}
            task={contextTask}
            onOpen={(task) => openTask(task.num)}
            contextAt={rowMenu}
            onClose={() => setRowMenu(null)}
            groupItems={
              selected.length > 1 && ids.has(contextTask.num)
                ? menuEntries
                : undefined
            }
          />
        )}
        {keyboard && !!selected.length && (
          <div className="fixed bottom-6 left-1/2 z-30 flex -translate-x-1/2 items-center gap-4 glass-sheet rounded-control px-4 py-2 shadow-lg">
            <span role="status">
              {t("taskSelection.count", { count: selected.length })}
            </span>
            <Menu
              open={menuOpen}
              onOpenChange={setMenuOpen}
              items={menuEntries}
              trigger={<button type="button">{t("webTasks.actions")}</button>}
            />
            <button type="button" onClick={clear}>
              {t("taskSelection.clear")}
            </button>
          </div>
        )}
        {picker && (
          <Dialog
            open
            onOpenChange={(open) => !open && setPicker(null)}
            title={t("webTasks.actions")}
          >
            <PickerCommand
              kind={picker.field}
              values={{
                project: picker.tasks.find(product)?.project,
                weight: picker.tasks.every((t) => t.weight === "hard")
                  ? "hard"
                  : undefined,
              }}
              onSelect={(value) => {
                const { field, tasks } = picker;
                setPicker(null);
                void apply(tasks, ({ num: id }) => {
                  switch (field) {
                    case "assignee":
                      return {
                        name: "task.assign",
                        input: { id, assignee: value },
                      };
                    case "side":
                      return {
                        name: "task.update",
                        input: { id, side: value as Side | null },
                      };
                    case "project":
                      return {
                        name: "task.update",
                        input: { id, project: value },
                      };
                    case "plan":
                      return { name: "todo.plan", input: { id, on: value } };
                  }
                });
              }}
            />
          </Dialog>
        )}
      </>
    ),
  };
}

export const SelectionContext = createContext<ReturnType<
  typeof useTaskSelection
> | null>(null);
export const useListSelection = () => useContext(SelectionContext);
