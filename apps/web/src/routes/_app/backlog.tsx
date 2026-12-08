import { useQueryClient } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { useMemo } from "react";
import { useShortcut } from "../../keyboard/registry";
import { opKey, opQuery } from "../../lib/api";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useShell } from "../../shell/shell-state";
import { useTaskActions } from "../../tasks/actions";
import type { TaskCard, TaskFilter } from "../../tasks/model";
import { useTasks } from "../../tasks/queries";
import { TaskList, type TaskSection } from "../../tasks/TaskList";
import { Button } from "../../ui/Button";
import { IconCalendar, IconMore, IconToday, IconTrash } from "../../ui/icons";
import { Menu } from "../../ui/Menu";
import { Trash, trashFilter } from "../../views/Trash";

const backlog: TaskFilter = { statuses: ["backlog"], limit: 500 };
const WEEK = 7 * 86_400_000;

type BacklogSearch = { papierkorb?: true };

export const Route = createFileRoute("/_app/backlog")({
  validateSearch: (search: Record<string, unknown>): BacklogSearch => ({
    ...(search.papierkorb === true ||
    search.papierkorb === "1" ||
    search.papierkorb === "true"
      ? { papierkorb: true }
      : {}),
  }),
  loader: ({ context: { queryClient } }) =>
    Promise.all([
      queryClient.query(opQuery("task.list", backlog)),
      queryClient.query(opQuery("task.list", trashFilter)).catch(() => null),
    ]),
  head: () => ({ meta: [{ title: "Backlog · Zack" }] }),
  component: Backlog,
});

/** Soonest to expire first; tasks with a deadline after them, by date. */
function backlogSections(tasks: TaskCard[]): TaskSection[] {
  const dated = tasks
    .filter((t) => t.dueOn)
    .sort((a, b) => (a.dueOn ?? "").localeCompare(b.dueOn ?? ""));
  const expiring = tasks
    .filter((t) => !t.dueOn)
    .sort((a, b) => (a.expiresAt ?? "").localeCompare(b.expiresAt ?? ""));
  return [
    { id: "expiring", tasks: expiring },
    { id: "dated", label: "Mit Termin", tasks: dated },
  ];
}

function Backlog() {
  const { papierkorb } = Route.useSearch();
  const { tasks } = useTasks(backlog);
  const sections = useMemo(() => backlogSections(tasks), [tasks]);
  const shell = useShell();
  const actions = useTaskActions();
  const client = useQueryClient();

  const today = (task: TaskCard) =>
    actions.setStatus(task, "todo", "In Heute geholt");
  const drop = (task: TaskCard) =>
    actions.setStatus(task, "trash", "Weg damit");
  // Seven more days, shown at once; the server answer replaces it.
  const extend = (task: TaskCard) => {
    if (task.dueOn) return;
    const key = opKey("task.list", backlog);
    const previous = client.getQueryData<TaskCard[]>(key);
    client.setQueryData<TaskCard[]>(key, (rows) =>
      rows?.map((row) =>
        row.num === task.num
          ? {
              ...row,
              expiresAt: new Date(
                Math.max(Date.now(), Date.parse(row.expiresAt ?? "") || 0) +
                  WEEK,
              ).toISOString(),
            }
          : row,
      ),
    );
    actions
      .run({
        task,
        name: "task.extend",
        input: { id: task.num },
        undoLabel: "Verlängert",
      })
      .catch(() => client.setQueryData(key, previous));
  };

  const selected = () =>
    shell.selected?.status === "backlog" ? shell.selected : null;
  const on = (run: (task: TaskCard) => void) => () => {
    const task = selected();
    if (task) run(task);
  };
  useShortcut("task.today", on(today));
  useShortcut("task.extend", on(extend));
  useShortcut("task.drop", on(drop));

  const expiringSoon = tasks.filter(
    (t) => t.expiresAt && Date.parse(t.expiresAt) - Date.now() <= 86_400_000,
  ).length;

  return (
    <PageColumn>
      <PageHeader
        title="Backlog"
        meta={
          tasks.length > 0 ? (
            <>
              <span className="tabular">{tasks.length}</span>{" "}
              {tasks.length === 1 ? "Aufgabe" : "Aufgaben"}
              {expiringSoon > 0 && (
                <>
                  <span className="px-1.5 text-text-3">·</span>
                  <span className="tabular text-danger">
                    {expiringSoon} {expiringSoon === 1 ? "läuft" : "laufen"}{" "}
                    bald ab
                  </span>
                </>
              )}
            </>
          ) : (
            "Deine Aufgaben für später"
          )
        }
      />
      <TaskList
        sections={sections}
        empty="Der Backlog ist leer."
        emptyHint="Was du für später aufhebst, wartet hier 7 Tage. Mit Termin bleibt es, bis er näher rückt."
        rowActions={(task) => (
          <Menu
            label="Aktionen"
            trigger={
              <Button
                variant="ghost"
                size="sm"
                square
                aria-label={`Aktionen für ${task.title}`}
                icon={<IconMore size={16} />}
              />
            }
            items={[
              {
                label: "In Heute holen",
                icon: <IconToday size={14} />,
                shortcut: "task.today",
                onSelect: () => today(task),
              },
              {
                label: "Um 7 Tage verlängern",
                icon: <IconCalendar size={14} />,
                shortcut: "task.extend",
                disabled: !!task.dueOn,
                onSelect: () => extend(task),
              },
              "separator",
              {
                label: "Weg damit",
                icon: <IconTrash size={14} />,
                shortcut: "task.drop",
                tone: "danger",
                onSelect: () => drop(task),
              },
            ]}
          />
        )}
      />
      <Trash defaultOpen={Boolean(papierkorb)} />
    </PageColumn>
  );
}
