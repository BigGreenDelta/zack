import {
  openStatuses,
  type Priority,
  type Status,
  type TaskFilter,
  type Tier,
  tiers,
  type Weight,
} from "../tasks/model";

/** Status filter: one status, or everything including done. Absent = open. */
export type StatusFilter = Status | "alle";

/** The filters of /alle, as they appear in the URL (shareable links). */
export type AlleSearch = {
  wer?: string;
  projekt?: string;
  ebene?: Tier;
  gewicht?: Weight;
  prio?: Priority;
  status?: StatusFilter;
  tag?: string;
};

/** Person filter value for "nobody assigned". */
export const NOBODY = "niemand";

const slug = /^[a-z0-9][a-z0-9-]{0,79}$/;
const weights: Weight[] = ["big", "hard", "easy"];
const priorities: Priority[] = ["high", "mid", "low"];
const statuses: StatusFilter[] = [...openStatuses, "done", "trash", "alle"];

const pick = <T extends string>(value: unknown, allowed: readonly T[]) =>
  allowed.includes(value as T) ? (value as T) : undefined;
const text = (value: unknown, pattern: RegExp) =>
  typeof value === "string" && pattern.test(value) ? value : undefined;

/** Keeps only valid filters; anything else in the URL is dropped. */
export function parseAlleSearch(search: Record<string, unknown>): AlleSearch {
  const result: AlleSearch = {
    wer: text(search.wer, slug),
    projekt: text(search.projekt, slug),
    ebene: pick(search.ebene, tiers),
    gewicht: pick(search.gewicht, weights),
    prio: pick(search.prio, priorities),
    status: pick(search.status, statuses),
    tag: text(search.tag, /^.{1,60}$/),
  };
  if (result.projekt) result.ebene = undefined;
  return Object.fromEntries(
    Object.entries(result).filter(([, value]) => value !== undefined),
  ) as AlleSearch;
}

export const filterKeys = [
  "wer",
  "projekt",
  "ebene",
  "gewicht",
  "prio",
  "status",
  "tag",
] as const satisfies readonly (keyof AlleSearch)[];

/** The `task.list` input for a set of filters. */
export function toTaskFilter(search: AlleSearch): TaskFilter {
  return {
    ...(search.wer
      ? { assignee: search.wer === NOBODY ? null : search.wer }
      : {}),
    ...(search.projekt ? { project: search.projekt } : {}),
    ...(search.ebene ? { tier: search.ebene } : {}),
    ...(search.gewicht ? { weight: search.gewicht } : {}),
    ...(search.prio ? { priority: search.prio } : {}),
    ...(search.tag ? { tag: search.tag } : {}),
    statuses:
      search.status === "alle"
        ? [...openStatuses, "done"]
        : search.status
          ? [search.status]
          : openStatuses,
    limit: 500,
  };
}
