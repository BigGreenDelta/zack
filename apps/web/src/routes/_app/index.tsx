import { createFileRoute, Link } from "@tanstack/react-router";
import { useMemo } from "react";
import { RoutinesPage } from "../../asse/Routines";
import { opQuery } from "../../lib/api";
import { useAreaOn } from "../../shell/areas";
import { FirstSteps } from "../../shell/FirstSteps";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useOpenTask } from "../../shell/shell-state";
import { TranscriptButton } from "../../sources/TranscriptDrop";
import { DayBar } from "../../tasks/DayBar";
import {
  isoDate,
  plannedLater,
  type TaskCard,
  type TaskFilter,
} from "../../tasks/model";
import { useTasks } from "../../tasks/queries";
import { TaskList, type TaskSection } from "../../tasks/TaskList";
import { TodayTime } from "../../time/Timer";

const heute: TaskFilter = {
  mine: true,
  statuses: ["draft", "todo", "doing", "review"],
  limit: 500,
};

export const Route = createFileRoute("/_app/")({
  validateSearch: (search: Record<string, unknown>): { routinen?: true } =>
    search.routinen === true ? { routinen: true } : {},
  loader: ({ context }) =>
    context.queryClient.query(opQuery("task.list", heute)),
  head: () => ({ meta: [{ title: "Heute · Zack" }] }),
  component: Heute,
});

const started = (a: TaskCard, b: TaskCard) =>
  Number(b.status === "doing") - Number(a.status === "doing");

/**
 * My list: high priority on top, then today, then yesterday's carry-over,
 * then drafts waiting for me (dashed).
 */
function heuteSections(tasks: TaskCard[], today: string): TaskSection[] {
  const drafts = tasks.filter((t) => t.status === "draft");
  const real = tasks.filter((t) => t.status !== "draft");
  const high = real.filter((t) => t.priority === "high");
  const rest = real.filter((t) => t.priority !== "high");
  const carry = rest.filter((t) => t.plannedOn && t.plannedOn < today);
  const now = rest.filter((t) => !carry.includes(t));
  return [
    { id: "high", tasks: [...high].sort(started) },
    { id: "today", tasks: [...now].sort(started) },
    { id: "carry", label: "Von gestern", tasks: [...carry].sort(started) },
    { id: "drafts", label: "Entwürfe, warten auf dich", tasks: drafts },
  ];
}

const longDate = new Intl.DateTimeFormat("de-DE", {
  weekday: "long",
  day: "numeric",
  month: "long",
});

function Heute() {
  const { routinen } = Route.useSearch();
  const openTask = useOpenTask();
  const today = isoDate(new Date());
  const all = useTasks(heute).tasks;
  // Planned for a later day: it shows up on that day, not before.
  const tasks = useMemo(
    () => all.filter((task) => !plannedLater(task, today)),
    [all, today],
  );
  const sections = useMemo(() => heuteSections(tasks, today), [tasks, today]);
  const open = useMemo(
    () => tasks.filter((t) => t.status !== "draft"),
    [tasks],
  );
  return (
    <PageColumn>
      <PageHeader
        title="Heute"
        actions={
          <div className="flex items-center gap-3">
            <Link
              to="/"
              search={(previous) => ({
                ...previous,
                routinen: routinen ? undefined : true,
              })}
              className="text-meta text-text-2"
            >
              {routinen ? "Zu Heute" : "Routinen"}
            </Link>
            <TranscriptButton />
          </div>
        }
        meta={
          // Server and browser may sit in different time zones around midnight.
          <time suppressHydrationWarning>{longDate.format(new Date())}</time>
        }
        aside={
          <div className="flex flex-wrap items-center gap-3">
            <DayBar open={open} />
            <EnabledTodayTime />
          </div>
        }
      />
      {routinen ? (
        <div className="asse">
          <RoutinesPage openTask={openTask} />
        </div>
      ) : (
        <>
          <FirstSteps />
          <TaskList
            sections={sections}
            hideAssignee
            empty="Nichts offen für heute."
            emptyHint="Neue Aufgaben für dich landen hier. Was liegen bleibt, wandert nach einem Tag in den Backlog."
          />
        </>
      )}
    </PageColumn>
  );
}

function EnabledTodayTime() {
  return useAreaOn("time") ? <TodayTime /> : null;
}
