import { taskFieldLimits } from "@zack/core/task-field-limits";
import { type KeyboardEvent, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { cx } from "../ui/cx";
import { field as fieldStyle } from "../ui/Input";
import type { FieldValue, TaskField } from "./data";
import { isStarted, shownNumber, typedNumber } from "./number";

export const selectStyle =
  "well select-field h-10 w-full rounded-control px-3 text-body text-text outline-none focus-visible:outline-solid max-sm:h-11 max-sm:text-[16px] pointer-coarse:h-11";
export const inputStyle = cx(
  fieldStyle,
  "h-10 min-w-0 rounded-control px-3 max-sm:h-11 max-sm:text-[16px] pointer-coarse:h-11",
);

/** The plain control for a field's kind; `null` is "not set". */
export function FieldControl({
  field,
  value,
  onChange,
  onEnter,
  autoFocus,
}: {
  field: TaskField;
  value: FieldValue | undefined;
  onChange: (value: FieldValue) => void;
  onEnter?: (event: KeyboardEvent) => void;
  autoFocus?: boolean;
}) {
  const t = useT();
  const language = useLanguage();
  const isNumber = field.kind === "number";
  const number = typeof value === "number" ? value : null;
  const [typed, setTyped] = useState(() => shownNumber("", number, language));
  if (field.kind === "choice" || field.kind === "checkbox")
    return (
      <select
        aria-label={field.name}
        className={selectStyle}
        value={value === true ? "true" : typeof value === "string" ? value : ""}
        onChange={(event) =>
          onChange(
            field.kind === "checkbox"
              ? event.target.value === "true" || null
              : event.target.value || null,
          )
        }
      >
        <option value="">
          {t(field.kind === "checkbox" ? "fields.notTicked" : "fields.notSet")}
        </option>
        {field.kind === "checkbox" ? (
          <option value="true">{t("fields.ticked")}</option>
        ) : (
          field.choices?.map((choice) => (
            <option key={choice} value={choice}>
              {choice}
            </option>
          ))
        )}
      </select>
    );
  const shown = isNumber
    ? shownNumber(typed, number, language)
    : String(value ?? "");
  // Half a number is no number: the form then says so and stays.
  const unfinished =
    isNumber && shown !== "" && typedNumber(shown, language) === null;
  return (
    <input
      aria-label={field.name}
      // biome-ignore lint/a11y/noAutofocus: opened on purpose by the user
      autoFocus={autoFocus}
      // A number input hides a half-typed number, and some refuse the comma.
      type={isNumber ? "text" : field.kind}
      autoComplete={isNumber ? "off" : undefined}
      aria-invalid={unfinished || undefined}
      // Matches no text at all.
      pattern={unfinished ? "" : undefined}
      maxLength={field.kind === "text" ? taskFieldLimits.text : undefined}
      value={shown}
      onChange={(event) => {
        const text = event.target.value;
        if (!isNumber) return onChange(text || null);
        const next = text.trim();
        if (!isStarted(next, language)) return;
        setTyped(next);
        onChange(typedNumber(next, language));
      }}
      onKeyDown={(event) => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing)
          onEnter?.(event);
      }}
      className={cx(inputStyle, field.kind !== "text" && "tabular")}
    />
  );
}
