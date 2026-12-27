import { useQuery } from "@tanstack/react-query";
import type { Envelope, OpOutput } from "@zack/core";
import { useState } from "react";
import { useT } from "../i18n";
import { useOpenTask } from "../shell/shell-state";
import { cx } from "../ui/cx";
import { Popover } from "../ui/Menu";
import { metaLink } from "../ui/MetaLine";
import { useTaskKeyLookup } from "./key-index";
import { taskId } from "./model";

type Pulse = OpOutput<"prime">["pulse"];

/** Read-only 24h pulse — never writes prime.checkpoint or locks workspace writes. */
const pulseQuery = {
  queryKey: ["pulse"] as const,
  staleTime: 60_000,
  // Live through the stream (lib/api.ts); the minute tick and a returning
  // reader age out what is older than a day.
  refetchOnWindowFocus: true,
  refetchInterval: 60_000,
  queryFn: async (): Promise<Pulse> => {
    const res = await fetch("/api/v1/pulse", { credentials: "same-origin" });
    if (!res.ok) throw new Error(`pulse ${res.status}`);
    const body = (await res.json()) as Envelope<Pulse>;
    if (!body.ok) throw new Error(body.error.message);
    return body.data;
  },
};

/**
 * What agents finished, what colleagues finished that you handed over, and
 * whose blocker was resolved in the last 24 hours, each with who did it: one
 * more fact in Heute's meta line, open to the tasks themselves. Nothing
 * happened, nothing shows: there is never a "0 done" line.
 */
export function PulseFact() {
  const t = useT();
  const openTask = useOpenTask();
  const { data } = useQuery(pulseQuery);
  const [open, setOpen] = useState(false);

  const keyFor = useTaskKeyLookup(open);
  if (!data) return null;
  const people = data.completedByPeople ?? [];
  const done = [...people, ...data.completedByAgents];
  const unblocked = data.unblocked;
  if (done.length === 0 && unblocked.length === 0) return null;
  const show = (num: number) => {
    setOpen(false);
    openTask(num);
  };

  return (
    <Popover
      open={open}
      onOpenChange={setOpen}
      align="start"
      className="max-h-[min(420px,60dvh)] w-[min(380px,calc(100vw-32px))] overflow-y-auto overscroll-contain p-1.5"
      trigger={
        <button
          type="button"
          title={t("webTasks.pulseLabel")}
          className={cx(metaLink, "tabular data-[popup-open]:text-text")}
        >
          {[
            done.length > 0 &&
              t(
                people.length ? "webTasks.pulseDoneAll" : "webTasks.pulseDone",
                { count: done.length },
              ),
            unblocked.length > 0 &&
              t("webTasks.pulseUnblocked", { count: unblocked.length }),
          ]
            .filter(Boolean)
            .join(", ")}
        </button>
      }
    >
      {done.length > 0 && (
        <PulseGroup
          label={t("webTasks.pulseDoneGroup")}
          tasks={done.map((task) => ({
            num: task.num,
            key: keyFor(task.num),
            title: task.title,
            by: task.byHandle,
          }))}
          onOpen={show}
        />
      )}
      {unblocked.length > 0 && (
        <PulseGroup
          label={t("webTasks.pulseUnblockedGroup")}
          tasks={unblocked.map((task) => ({
            num: task.num,
            key: keyFor(task.num),
            title: task.title,
            by: task.byHandle,
          }))}
          onOpen={show}
        />
      )}
    </Popover>
  );
}

function PulseGroup({
  label,
  tasks,
  onOpen,
}: {
  label: string;
  tasks: { num: number; key: string; title: string; by?: string }[];
  onOpen: (num: number) => void;
}) {
  return (
    <div>
      <h3 className="px-2.5 pt-1.5 pb-1 text-eyebrow font-semibold text-text-3">
        {label}
      </h3>
      <ul>
        {tasks.map((task) => (
          <li key={task.num}>
            <button
              type="button"
              onClick={() => onOpen(task.num)}
              className="press flex min-h-9 w-full items-center gap-2.5 rounded-[10px] px-2.5 text-left text-meta outline-none hover-fine:bg-fill-1 focus-visible:outline-2 focus-visible:outline-strom pointer-coarse:min-h-11"
            >
              <span className="tabular shrink-0 font-mono text-[12.5px] text-text-3">
                {taskId(task)}
              </span>
              <span className="min-w-0 flex-1 truncate text-text">
                {task.title}
              </span>
              {task.by && (
                <span className="max-w-2/5 shrink-0 truncate font-mono text-[12.5px] text-text-2">
                  @{task.by}
                </span>
              )}
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
