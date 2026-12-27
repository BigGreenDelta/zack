import type { OpInput, OpOutput } from "@zack/core";
import { opQuery } from "../lib/api";

export type Dashboard = OpOutput<"ai.chores">;
export type Candidate = Dashboard["agents"][number];
export type PickRow = Dashboard["picks"][number];
export type Choice = OpInput<"ai.chore_picks">["picks"][number];
export type Ask = OpInput<"ai.chore_request">;

export const choresQuery = opQuery("ai.chores", {});
// Inbox events are private to the recipient. Refresh the owner's list while waiting.
export const liveChores = {
  ...choresQuery,
  refetchInterval: ({ state }: { state: { data?: Dashboard } }) =>
    state.data?.requests.some((r) => r.state === "requested") ? 2_000 : 30_000,
};

export function groupPicks<T extends Choice>(picks: T[]) {
  return Array.from(
    groupBy(picks, (p) => p.agent),
    ([agent, rows]) => ({ agent, rows }),
  );
}

export function movePick<T>(list: T[], from: number, to: number) {
  const next = [...list];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}

export function requestState(requests: Dashboard["requests"], ask: Ask) {
  const mine = requests.filter((r) => r.agent === ask.agent);
  const match = mine.find(
    (r) =>
      r.kind === (ask.connection ? "work" : ask.project ? "view" : "enable") &&
      r.project === (ask.project ?? null) &&
      r.connection === (ask.connection ?? null),
  );
  if (match?.state === "requested") return "requested";
  if (mine.some((r) => r.state === "requested")) return "busy";
  if (match?.state === "declined") return "declined";
  return "available";
}

export const personal = (job: string) => !job.startsWith("memory.");

export function activity(work: Dashboard["work"]) {
  const rows = groupBy(work, (r) =>
    JSON.stringify([
      r.job,
      r.state,
      r.agent,
      r.reason,
      r.attempts,
      r.retried,
      r.retryId,
      r.source?.id,
    ]),
  );
  return Array.from(rows, ([key, items]) => ({
    ...items[0],
    key,
    count: items.length,
  })).sort((a, b) => Number(!!a.finishedAt) - Number(!!b.finishedAt));
}

function groupBy<T>(rows: T[], key: (row: T) => string) {
  const groups = new Map<string, T[]>();
  for (const row of rows) {
    const id = key(row);
    const group = groups.get(id);
    if (group) group.push(row);
    else groups.set(id, [row]);
  }
  return groups;
}
