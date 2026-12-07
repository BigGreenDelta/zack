import { createFileRoute } from "@tanstack/react-router";
import { useMemo } from "react";
import { opQuery } from "../../lib/api";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useShell } from "../../shell/shell-state";
import { TranscriptButton } from "../../sources/TranscriptDrop";
import { isoDate, type TaskCard, type TaskFilter } from "../../tasks/model";
import { useTasks } from "../../tasks/queries";
import { TaskList, type TaskSection } from "../../tasks/TaskList";
import { IconPlus } from "../../ui/icons";
import { Kbd } from "../../ui/Kbd";

const heute: TaskFilter = {
  mine: true,
  statuses: ["draft", "todo", "doing", "review"],
  limit: 500,
};

export const Route = createFileRoute("/_app/")({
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
    { id: "drafts", label: "Entwürfe", tasks: drafts },
  ];
}

const longDate = new Intl.DateTimeFormat("de-DE", {
  weekday: "long",
  day: "numeric",
  month: "long",
});

function Heute() {
  const { tasks } = useTasks(heute);
  const { openComposer } = useShell();
  const today = isoDate(new Date());
  const sections = useMemo(() => heuteSections(tasks, today), [tasks, today]);
  const open = tasks.filter((t) => t.status !== "draft").length;
  return (
    <PageColumn>
      <PageHeader
        title="Heute"
        actions={<TranscriptButton />}
        meta={
          <>
            {/* Server and browser may sit in different time zones around midnight. */}
            <time suppressHydrationWarning>{longDate.format(new Date())}</time>
            {open > 0 && (
              <>
                <span className="px-1.5 text-text-3">·</span>
                <span className="tabular">{open} offen</span>
              </>
            )}
          </>
        }
      />
      <TaskList
        sections={sections}
        hideAssignee
        footer={
          <button
            type="button"
            onClick={() => openComposer()}
            className="press group mt-1 flex h-11 items-center gap-3 rounded-card px-3.5 text-meta text-text-3 outline-none transition-colors duration-150 hover-fine:bg-white/[0.025] hover-fine:text-text-2 focus-visible:ring-2 focus-visible:ring-chrome/50"
          >
            <span className="flex size-[18px] items-center justify-center">
              <IconPlus size={14} />
            </span>
            <span className="flex-1 text-left">Aufgabe hinzufügen</span>
            <Kbd
              shortcut="newTask"
              className="opacity-0 transition-opacity duration-150 group-hover:opacity-100"
            />
          </button>
        }
      />
    </PageColumn>
  );
}
