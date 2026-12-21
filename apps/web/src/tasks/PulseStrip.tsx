import { useQuery } from "@tanstack/react-query";
import type { Envelope, OpOutput } from "@zack/core";
import { useEffect, useId, useState } from "react";
import { useT } from "../i18n";
import { useOpenTask } from "../shell/shell-state";
import { cx } from "../ui/cx";
import { IconChevron, IconClose } from "../ui/icons";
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

const hiddenKey = "zack:pulse-hidden";

/** The newest moment in the pulse: hidden stays hidden until something newer. */
const newest = (pulse: Pulse) =>
  [
    ...pulse.completedByAgents.map((task) => task.doneAt),
    ...pulse.unblocked.map((task) => task.unblockedAt),
  ].reduce((latest, at) => (at > latest ? at : latest), "");

function readHidden() {
  try {
    return sessionStorage.getItem(hiddenKey) ?? "";
  } catch {
    return "";
  }
}

/**
 * "Arbeitet dir entgegen": one quiet line on Heute when agents finished or
 * unblocked work of yours in the last 24 hours, open to the tasks themselves.
 * Nothing happened, nothing shows: there is never a "0 done" line. Hidden
 * with × for this visit, until an agent does something new.
 */
export function PulseStrip() {
  const t = useT();
  const openTask = useOpenTask();
  const { data } = useQuery(pulseQuery);
  const [open, setOpen] = useState(false);
  const [hidden, setHidden] = useState("");
  const drawer = useId();
  useEffect(() => setHidden(readHidden()), []);

  if (!data) return null;
  const done = data.completedByAgents;
  const unblocked = data.unblocked;
  if (done.length === 0 && unblocked.length === 0) return null;
  const latest = newest(data);
  if (hidden && hidden >= latest) return null;

  const hide = () => {
    setHidden(latest);
    try {
      sessionStorage.setItem(hiddenKey, latest);
    } catch {
      // Hidden for as long as the page stays open.
    }
  };

  const summary = [
    done.length > 0 && t("webTasks.pulseDone", { count: done.length }),
    unblocked.length > 0 &&
      t("webTasks.pulseUnblocked", { count: unblocked.length }),
  ].filter(Boolean);

  return (
    <section aria-label={t("webTasks.pulseLabel")} className="mb-4">
      <div className="glass-chip flex min-h-10 items-center rounded-[14px] pl-1 text-meta">
        <button
          type="button"
          aria-expanded={open}
          aria-controls={drawer}
          onClick={() => setOpen((now) => !now)}
          className="press flex min-h-10 min-w-0 flex-1 items-center gap-2.5 rounded-[12px] px-2.5 text-left outline-none focus-visible:outline-2 focus-visible:outline-strom pointer-coarse:min-h-11"
        >
          <span
            aria-hidden="true"
            className="size-2 shrink-0 rounded-full [background:var(--schimmer-line)]"
          />
          <span className="tabular min-w-0 flex-1 truncate font-medium text-text">
            {summary.join(" · ")}
          </span>
          <IconChevron
            size={12}
            className={cx(
              "shrink-0 text-text-3 transition-transform duration-200 ease-[var(--ease-out)] motion-reduce:transition-none",
              open && "rotate-90",
            )}
          />
        </button>
        <button
          type="button"
          onClick={hide}
          aria-label={t("webTasks.pulseHide")}
          title={t("webTasks.pulseHide")}
          className="press mr-1 grid size-8 shrink-0 place-items-center rounded-full text-text-3 outline-none hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-2 focus-visible:outline-strom pointer-coarse:size-11"
        >
          <IconClose size={12} />
        </button>
      </div>
      <div
        id={drawer}
        inert={!open}
        className={cx(
          "grid transition-[grid-template-rows,opacity] duration-200 ease-[var(--ease-out)] motion-reduce:transition-none",
          open ? "grid-rows-[1fr] opacity-100" : "grid-rows-[0fr] opacity-0",
        )}
      >
        <div className="min-h-0 overflow-hidden">
          <div className="flex flex-col gap-2 px-1 pt-2">
            {done.length > 0 && (
              <PulseGroup
                label={t("webTasks.pulseDoneGroup")}
                tasks={done.map((task) => ({
                  num: task.num,
                  title: task.title,
                  by: task.byHandle,
                }))}
                onOpen={openTask}
              />
            )}
            {unblocked.length > 0 && (
              <PulseGroup
                label={t("webTasks.pulseUnblockedGroup")}
                tasks={unblocked.map((task) => ({
                  num: task.num,
                  title: task.title,
                }))}
                onOpen={openTask}
              />
            )}
          </div>
        </div>
      </div>
    </section>
  );
}

function PulseGroup({
  label,
  tasks,
  onOpen,
}: {
  label: string;
  tasks: { num: number; title: string; by?: string }[];
  onOpen: (num: number) => void;
}) {
  return (
    <div>
      <h3 className="px-2.5 pb-0.5 text-eyebrow font-semibold text-text-3">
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
                {taskId(task.num)}
              </span>
              <span className="min-w-0 flex-1 truncate text-text">
                {task.title}
              </span>
              {task.by && (
                <span className="shrink-0 font-mono text-[12.5px] text-text-2 max-sm:hidden">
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
