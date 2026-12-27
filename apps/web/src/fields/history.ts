import { formatDayMonthYear, formatNumber, type Language } from "@zack/i18n";
import type { Description } from "../history/describe";
import type { Translate } from "../i18n";
import type { Project } from "../tasks/model";
import type { FieldValues } from "./data";

type Snapshot = Record<string, unknown> | null;

/** What changed in a task's custom fields: the one value, or which fields. */
export function describeValues(
  t: Translate,
  ref: string,
  changed: unknown,
  language: Language,
) {
  const entries = Object.entries((changed ?? {}) as FieldValues);
  const [field, value] = entries[0] ?? ["", null];
  if (entries.length !== 1)
    return t("fields.historySeveral", {
      ref,
      fields: entries.map(([name]) => name).join(", "),
    });
  if (value === null) return t("fields.historyCleared", { field, ref });
  const text =
    value === true
      ? t("fields.ticked")
      : typeof value === "number"
        ? formatNumber(language, value, { maximumFractionDigits: 6 })
        : /^\d{4}-\d{2}-\d{2}$/.test(String(value))
          ? formatDayMonthYear(language, `${value}T12:00:00`)
          : String(value);
  return t("fields.historySet", {
    field,
    ref,
    value: text.length > 60 ? `${text.slice(0, 59)}…` : text,
  });
}

/** A change to a project's fields; the server files it under the project. */
export function describeField(
  t: Translate,
  op:
    | "field.group"
    | "field.add"
    | "field.update"
    | "field.archive"
    | "field.restore",
  before: Snapshot,
  after: Snapshot,
  project: Project | undefined,
): Description {
  const name = (row: Snapshot) =>
    String((row?.taskField as { name?: string } | undefined)?.name ?? "");
  const field = name(after);
  const from = name(before);
  const where = { project: project?.name ?? t("webHistory.aProject") };
  if (op === "field.group")
    return {
      text: field
        ? t("fields.historyGroup", { field, ...where })
        : t("fields.historyUngroup", where),
      target: project ? { to: "project", slug: project.slug } : undefined,
    };
  return {
    text:
      op === "field.add"
        ? t("fields.historyAdd", { field, ...where })
        : op === "field.archive"
          ? t("fields.historyArchive", { field, ...where })
          : op === "field.restore"
            ? t("fields.historyRestore", { field, ...where })
            : from !== field
              ? t("fields.historyRename", { from, to: field, ...where })
              : t("fields.historyUpdate", { field, ...where }),
    target: project ? { to: "project", slug: project.slug } : undefined,
  };
}
