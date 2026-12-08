import { useQuery } from "@tanstack/react-query";
import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useMemo } from "react";
import { useShortcut } from "../../keyboard/registry";
import { opQuery } from "../../lib/api";
import { useMe } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useShell } from "../../shell/shell-state";
import { useTaskActions } from "../../tasks/actions";
import type { TaskCard, TaskFilter } from "../../tasks/model";
import { useTasks } from "../../tasks/queries";
import { TaskList, type TaskSection } from "../../tasks/TaskList";
import { PageTabs } from "../../ui/PageTabs";
import { TrashList, trashFilter } from "../../views/Trash";

const backlog: TaskFilter = { statuses: ["backlog"], limit: 500 };
export const backlogTabs = ["meine", "alle", "papierkorb"] as const;
type BacklogTab = (typeof backlogTabs)[number];

export const Route = createFileRoute("/_app/backlog")({
  validateSearch: (search: Record<string, unknown>): { tab?: BacklogTab } => ({
    tab: backlogTabs.find((value) => value === search.tab),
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
  const { tab: requested } = Route.useSearch();
  const navigate = useNavigate({ from: Route.fullPath });
  const me = useMe();
  const { tasks } = useTasks(backlog);
  const { data: trashed = [] } = useQuery(opQuery("task.list", trashFilter));
  const tab: BacklogTab = requested ?? "meine";

  const mine = useMemo(
    () => tasks.filter((t) => t.assignee === me.handle),
    [tasks, me.handle],
  );
  const shown = tab === "alle" ? tasks : mine;
  const sections = useMemo(() => backlogSections(shown), [shown]);
  const shell = useShell();
  const actions = useTaskActions();

  const today = (task: TaskCard) =>
    actions.setStatus(task, "todo", "In Heute geholt");
  const drop = (task: TaskCard) =>
    actions.setStatus(task, "trash", "Weg damit");

  const selected = () =>
    shell.selected?.status === "backlog" ? shell.selected : null;
  const on = (run: (task: TaskCard) => void) => () => {
    const task = selected();
    if (task) run(task);
  };
  useShortcut("task.today", on(today), { enabled: tab !== "papierkorb" });
  useShortcut(
    "task.extend",
    on((task) => void actions.extend(task)),
    { enabled: tab !== "papierkorb" },
  );
  useShortcut("task.drop", on(drop), { enabled: tab !== "papierkorb" });

  const expiringSoon = shown.filter(
    (t) =>
      !t.dueOn &&
      t.expiresAt &&
      Date.parse(t.expiresAt) - Date.now() <= 86_400_000,
  ).length;

  const chooseTab = (next: BacklogTab) =>
    void navigate({
      search: (previous) => ({
        ...previous,
        tab: next === "meine" ? undefined : next,
      }),
      replace: true,
      resetScroll: false,
    });

  const trashCount =
    trashed.length >= (trashFilter.limit ?? 0)
      ? `${trashed.length}+`
      : trashed.length;

  return (
    <PageColumn>
      <PageHeader
        title={tab === "papierkorb" ? "Papierkorb" : "Backlog"}
        meta={
          tab === "papierkorb" ? (
            trashed.length > 0 ? (
              <>
                <span className="tabular">{trashCount}</span>{" "}
                {trashed.length === 1 ? "Aufgabe" : "Aufgaben"} im Papierkorb
              </>
            ) : (
              "Der Papierkorb ist leer."
            )
          ) : shown.length > 0 ? (
            <>
              <span className="tabular">{shown.length}</span>{" "}
              {shown.length === 1 ? "Aufgabe" : "Aufgaben"}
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
          ) : tab === "meine" ? (
            "Deine Aufgaben für später"
          ) : (
            "Keine Aufgaben im Backlog"
          )
        }
        tabs={
          <PageTabs
            label="Ansicht"
            tabs={[
              { id: "meine", label: "Meine", count: mine.length },
              { id: "alle", label: "Alle", count: tasks.length },
              {
                id: "papierkorb",
                label: "Papierkorb",
                count: trashed.length,
              },
            ]}
            value={tab}
            onChange={chooseTab}
          />
        }
      />
      {tab === "papierkorb" ? (
        <TrashList tasks={trashed} />
      ) : (
        <TaskList
          sections={sections}
          hideAssignee={tab === "meine"}
          empty={
            tab === "meine" ? "Dein Backlog ist leer." : "Der Backlog ist leer."
          }
          emptyHint={
            tab === "meine" && tasks.length > 0
              ? `Im Team-Backlog warten noch ${tasks.length} Aufgaben unter „Alle“.`
              : "Was für später aufgehoben wird, wartet hier 7 Tage. Mit Termin bleibt es, bis er näher rückt."
          }
        />
      )}
    </PageColumn>
  );
}
