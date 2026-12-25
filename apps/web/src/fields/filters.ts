import { taskFieldLimits } from "@zack/core/task-field-limits";
import type { FieldValue, TaskField } from "./data";

type Range = { from?: string | number; to?: string | number };
/** One condition on a custom field; `null` is "not set". */
export type FieldFilter = FieldValue | Range;
export type FieldFilters = Record<string, FieldFilter>;

/** The custom-field part of a list's filters, as it stands in the URL. */
export type FieldSearch = {
  felder?: FieldFilters;
  /** Custom field to sort by, instead of the built-in orders. */
  feldsort?: string;
  absteigend?: true;
};
export const noFieldSearch: FieldSearch = {
  felder: undefined,
  feldsort: undefined,
  absteigend: undefined,
};

const isName = (name: string) =>
  name.length > 0 && name.length <= taskFieldLimits.name;
export const isRange = (value: unknown): value is Range =>
  typeof value === "object" && value !== null;

function parseFilter(value: unknown): FieldFilter | undefined {
  if (value === null || typeof value === "boolean") return value;
  if (typeof value === "number")
    return Number.isFinite(value) ? value : undefined;
  if (typeof value === "string")
    return value.trim() && value.length <= taskFieldLimits.text
      ? value
      : undefined;
  if (typeof value !== "object" || Array.isArray(value)) return undefined;
  const { from, to } = value as Record<string, unknown>;
  const edge = (side: unknown) =>
    typeof side === "number" || (typeof side === "string" && side)
      ? side
      : undefined;
  const range = {
    ...(edge(from) !== undefined ? { from: edge(from) } : {}),
    ...(edge(to) !== undefined ? { to: edge(to) } : {}),
  };
  return Object.keys(range).length ? range : undefined;
}

/** Keeps only what has the right shape; `usableFieldSearch` checks the fields. */
export function parseFieldSearch(search: Record<string, unknown>): FieldSearch {
  const felder = Object.fromEntries(
    Object.entries(isRange(search.felder) ? search.felder : {})
      .map(([name, value]) => [name, parseFilter(value)] as const)
      .filter(([name, value]) => isName(name) && value !== undefined)
      .slice(0, taskFieldLimits.fields),
  ) as FieldFilters;
  // A name like "2027" comes out of the address as a number.
  const feldsort = ["string", "number"].includes(typeof search.feldsort)
    ? String(search.feldsort)
    : "";
  return {
    felder: Object.keys(felder).length ? felder : undefined,
    feldsort: isName(feldsort) ? feldsort : undefined,
    absteigend:
      isName(feldsort) && search.absteigend === true ? true : undefined,
  };
}

const isDate = (value: unknown) =>
  typeof value === "string" && /^\d{4}-\d{2}-\d{2}$/.test(value);

function suits(field: TaskField, value: FieldFilter) {
  if (value === null) return true;
  const edges = isRange(value) ? [value.from, value.to] : [value];
  switch (field.kind) {
    case "text":
      return !isRange(value);
    case "choice":
      return !!field.choices?.includes(value as string);
    case "checkbox":
      return typeof value === "boolean";
    case "number":
      return edges.every(
        (edge) => edge === undefined || typeof edge === "number",
      );
    case "date":
      return edges.every((edge) => edge === undefined || isDate(edge));
  }
}

/**
 * Drops conditions on fields these projects do not have (any more): a shared
 * link or a remembered filter outlives a renamed or archived field, and the
 * server refuses a name it does not know.
 */
export function usableFieldSearch<T extends FieldSearch>(
  search: T,
  fields: TaskField[] | undefined,
): T {
  const { felder, feldsort, absteigend, ...rest } = search;
  if (!felder && !feldsort) return search;
  const kept = Object.entries(felder ?? {}).filter(([name, value]) =>
    fields?.some((field) => field.name === name && suits(field, value)),
  );
  const sorted = fields?.some((field) => field.name === feldsort);
  return {
    ...rest,
    ...(kept.length ? { felder: Object.fromEntries(kept) } : {}),
    ...(sorted ? { feldsort, ...(absteigend ? { absteigend } : {}) } : {}),
  } as T;
}

/** The custom-field part of a `task.list` input. */
export const toFieldFilter = ({
  felder,
  feldsort,
  absteigend,
}: FieldSearch) => ({
  ...(felder ? { customFields: felder } : {}),
  ...(feldsort ? { sortField: feldsort } : {}),
  ...(feldsort && absteigend ? { descending: true } : {}),
});
