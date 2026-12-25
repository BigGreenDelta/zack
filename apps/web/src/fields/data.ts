import { useQuery } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { formatDate, formatNumber, type Language } from "@zack/i18n";
import { useMemo } from "react";
import type { PlainKey } from "../i18n";
import { opQuery } from "../lib/api";

export type TaskField = OpOutput<"field.list">[number];
export type FieldKind = TaskField["kind"];
export type FieldValue = string | number | boolean | null;
export type FieldValues = Record<string, FieldValue>;

export const fieldKinds: FieldKind[] = [
  "text",
  "number",
  "date",
  "choice",
  "checkbox",
];
export const kindKey: Record<FieldKind, PlainKey> = {
  text: "fields.kindText",
  number: "fields.kindNumber",
  date: "fields.kindDate",
  choice: "fields.kindChoice",
  checkbox: "fields.kindCheckbox",
};

/** The fields in use in every open project: one small list for all pages. */
export const fieldsQuery = opQuery("field.list", {});

/** The fields of these projects, in order; `undefined` until they are known. */
export function useTaskFields(
  projects: readonly (string | null | undefined)[],
) {
  const { data } = useQuery(fieldsQuery);
  const slugs = projects.filter(Boolean).join(" ");
  return useMemo(
    () => data?.filter((field) => slugs.split(" ").includes(field.project)),
    [data, slugs],
  );
}

/** Not set and not ticked are the same: nothing to show. */
export const isSet = (value: FieldValue | undefined) =>
  value !== undefined && value !== null && value !== false && value !== "";

/** A set value as people read it; a tick box says its name. */
export function fieldText(
  field: Pick<TaskField, "name" | "kind">,
  value: FieldValue,
  language: Language,
) {
  if (field.kind === "checkbox") return field.name;
  if (field.kind === "number")
    return formatNumber(language, Number(value), { maximumFractionDigits: 6 });
  if (field.kind === "date")
    return formatDate(language, `${value}T12:00:00Z`, {
      dateStyle: "medium",
      timeZone: "UTC",
    });
  return String(value);
}

/** The values that belong to these fields; the rest came from another project. */
export const valuesFor = (fields: TaskField[], values: FieldValues) =>
  Object.fromEntries(
    fields.flatMap(({ name }) =>
      isSet(values[name]) ? [[name, values[name]]] : [],
    ),
  ) as FieldValues;
