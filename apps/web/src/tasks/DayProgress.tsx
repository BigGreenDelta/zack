import { useQuery } from "@tanstack/react-query";
import { slot, useT } from "../i18n";
import { opQuery } from "../lib/api";
import { isoDate } from "./model";

export const doneTodayQuery = opQuery("task.list", {
  mine: true,
  statuses: ["done"],
  limit: 100,
});

/** How far the day is, in words: "3 von 22 erledigt". Nothing on an empty day. */
export function DayProgress({ open }: { open: number }) {
  const t = useT();
  const { data } = useQuery(doneTodayQuery);
  const today = isoDate(new Date());
  const done = (data ?? []).filter(
    (task) => isoDate(new Date(task.updatedAt)) === today,
  ).length;
  const total = open + done;
  if (!total) return null;
  const [before, after] = t("webTasks.dayBarProgress", {
    done: slot,
    total,
  }).split(slot);
  return (
    <span className="tabular whitespace-nowrap">
      {before}
      <b className="font-semibold text-text">{done}</b>
      {after}
    </span>
  );
}
