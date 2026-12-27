import { createContext, useContext } from "react";
import { useLanguage, useT } from "../i18n";
import type { TaskCard } from "../tasks/model";
import { fieldText, isSet, useTaskFields } from "./data";

const SHOWN = 2;

/** In grouped projects the heading already names the choice. */
export const GroupedField = createContext<string | null>(null);

export const hasFieldValues = (task: Pick<TaskCard, "customFields">) =>
  Object.values(task.customFields ?? {}).some(isSet);

/**
 * A row's custom field values: the first two, the rest by number. A word says
 * enough by itself; a number or a date needs its field's name beside it.
 */
export function FieldMeta({ task }: { task: TaskCard }) {
  return hasFieldValues(task) ? <Values task={task} /> : null;
}

function Values({ task }: { task: TaskCard }) {
  const t = useT();
  const language = useLanguage();
  const fields = useTaskFields([task.project]);
  const grouped = useContext(GroupedField);
  const set = (fields ?? []).flatMap((field) => {
    if (field.kind === "choice" && grouped === field.name.toLowerCase())
      return [];
    const value = task.customFields?.[field.name];
    return value !== undefined && isSet(value)
      ? [{ field, text: fieldText(field, value, language) }]
      : [];
  });
  const full = ({ field, text }: (typeof set)[number]) =>
    field.kind === "checkbox"
      ? text
      : t("fields.withValue", { field: field.name, value: text });
  const rest = set.slice(SHOWN);
  return (
    <>
      {set.slice(0, SHOWN).map((item) => (
        <span
          key={item.field.id}
          title={full(item)}
          className="max-w-40 shrink-0 truncate"
        >
          {["number", "date"].includes(item.field.kind) && (
            <span className="text-text-3">{item.field.name} </span>
          )}
          {item.text}
        </span>
      ))}
      {rest.length > 0 && (
        <span
          title={rest.map(full).join("\n")}
          className="tabular shrink-0 text-text-3"
        >
          {t("fields.more", { count: rest.length })}
        </span>
      )}
    </>
  );
}
