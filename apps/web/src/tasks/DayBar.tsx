import { useQuery } from "@tanstack/react-query";
import { type CSSProperties, useEffect, useRef, useState } from "react";
import { slot, useT } from "../i18n";
import { opQuery } from "../lib/api";
import { type RingState, ringState } from "../ui/StateRing";
import { isoDate, type TaskCard, type TaskFilter } from "./model";

const doneMine: TaskFilter = { mine: true, statuses: ["done"], limit: 100 };
const order: RingState[] = [
  "done",
  "doing",
  "agent",
  "review",
  "blocked",
  "open",
];
const MAX_BLOCKS = 16;

/**
 * The day as blocks: one per task of today, and a finished task turns to
 * chrome. Reads today's finished tasks in addition to the open list.
 */
export function DayBar({ open }: { open: TaskCard[] }) {
  const t = useT();
  const { data } = useQuery(opQuery("task.list", doneMine));
  const today = isoDate(new Date());
  const done = (data ?? []).filter(
    (task) => isoDate(new Date(task.updatedAt)) === today,
  );
  const total = open.length + done.length;
  // A block that turns to chrome while you watch flashes once.
  const count = done.length;
  const seen = useRef<number | null>(null);
  const [flashFrom, setFlashFrom] = useState<number | null>(null);
  useEffect(() => {
    if (!data) return;
    if (seen.current !== null && count > seen.current)
      setFlashFrom(seen.current);
    seen.current = count;
  }, [count, data]);
  if (!total) return null;
  const states = [
    ...done.map((): RingState => "done"),
    ...open.map((task) => ringState(task)),
  ].sort((a, b) => order.indexOf(a) - order.indexOf(b));
  return (
    <div className="flex min-w-0 max-w-full flex-wrap items-center gap-3 text-meta text-text-2 max-md:w-full max-md:text-[14.5px]">
      <div
        className="day-blocks fit max-md:[--gap:2px]"
        style={
          { "--blocks": Math.min(states.length, MAX_BLOCKS) } as CSSProperties
        }
        aria-hidden="true"
      >
        {states.slice(0, MAX_BLOCKS).map((state, index) => (
          <i
            // biome-ignore lint/suspicious/noArrayIndexKey: blocks have no identity, only an order
            key={index}
            data-state={state}
            data-flash={
              flashFrom !== null && index >= flashFrom && index < count
                ? ""
                : undefined
            }
            style={
              state === "done"
                ? ({
                    "--bx": `${(index * 37 + 12) % 100}%`,
                    "--by": `${(index * 53 + 30) % 100}%`,
                  } as CSSProperties)
                : undefined
            }
          />
        ))}
      </div>
      <span className="tabular whitespace-nowrap">
        {(() => {
          const [before, after] = t("webTasks.dayBarProgress", {
            done: slot,
            total,
          }).split(slot);
          return (
            <>
              {before}
              <b className="font-semibold text-text">{done.length}</b>
              {after}
            </>
          );
        })()}
      </span>
    </div>
  );
}
