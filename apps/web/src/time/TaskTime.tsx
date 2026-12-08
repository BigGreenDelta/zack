import { useQuery } from "@tanstack/react-query";
import { opQuery } from "../lib/api";
import { useActors } from "../shell/data";
import type { TaskDetail } from "../tasks/model";
import { Button } from "../ui/Button";
import { useTimeSettings } from "./actions";
import { PinTaskButton } from "./Favourites";
import { dayLabel, duration, entryLabel, localDate } from "./model";
import { TaskTimerButton, useTimer } from "./Timer";

export function TaskTime({ task }: { task: TaskDetail }) {
  const timer = useTimer();
  const actors = useActors();
  const { zone } = useTimeSettings();
  const entries =
    useQuery(opQuery("time.list", { actor: "*", task: task.num, limit: 25 }))
      .data?.entries ?? [];
  if (task.status === "draft" || task.status === "trash") return null;
  return (
    <section
      aria-label="Zeit"
      className="space-y-3 rounded-card border border-line p-3.5"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-title font-semibold">
          Zeit{" "}
          <span className="ml-1 font-mono text-meta text-text-2">
            {duration(task.time.seconds)}
          </span>
        </h3>
        <TaskTimerButton task={task} />
      </div>
      {Object.entries(task.time.byActor).length > 0 && (
        <div className="flex flex-wrap gap-2 text-meta text-text-2">
          {Object.entries(task.time.byActor).map(([handle, seconds]) => (
            <span key={handle} className="rounded-full bg-fill-1 px-2.5 py-1">
              {actors.byHandle.get(handle)?.name ?? handle}{" "}
              <span className="font-mono">{duration(seconds)}</span>
            </span>
          ))}
        </div>
      )}
      {entries.length > 0 && (
        <ul className="max-h-44 overflow-y-auto divide-y divide-line">
          {entries.map((entry) => (
            <li
              key={entry.id}
              className="flex items-center justify-between gap-2 py-2 text-meta"
            >
              <div className="min-w-0">
                <p className="truncate">{entryLabel(entry)}</p>
                <p className="text-text-3">
                  {dayLabel(localDate(entry.startedAt, zone))} ·{" "}
                  {entry.person.name}
                </p>
              </div>
              <span className="shrink-0 font-mono text-text-2">
                {entry.endedAt ? duration(entry.seconds) : "Läuft"}
              </span>
            </li>
          ))}
        </ul>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          variant="secondary"
          onClick={() =>
            timer?.log({
              task: task.num,
              project: task.project ?? undefined,
              taskTitle: task.title,
            })
          }
        >
          Zeit nachtragen
        </Button>
        <PinTaskButton task={task} />
      </div>
    </section>
  );
}
