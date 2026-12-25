import type { KeyboardEvent } from "react";
import type { FieldValues, TaskField } from "./data";
import { FieldControl } from "./FieldControl";

/** The chosen project's custom fields in the composer's details. */
export function ComposerFields({
  fields,
  values,
  onChange,
  onEnter,
}: {
  fields: TaskField[];
  values: FieldValues;
  onChange: (values: FieldValues) => void;
  onEnter: (event: KeyboardEvent) => void;
}) {
  if (!fields.length) return null;
  return (
    <div className="grid gap-x-3 gap-y-2.5 px-6 pt-3 max-sm:px-5 sm:max-h-64 sm:grid-cols-2 sm:overflow-y-auto sm:pb-1">
      {fields.map((field) => (
        // biome-ignore lint/a11y/noLabelWithoutControl: wraps the control it is given
        <label
          key={field.id}
          className="flex min-w-0 flex-col gap-1.5 text-meta font-medium text-text-2"
        >
          <span className="truncate">{field.name}</span>
          <FieldControl
            field={field}
            value={values[field.name]}
            onChange={(value) => onChange({ ...values, [field.name]: value })}
            onEnter={onEnter}
          />
        </label>
      ))}
    </div>
  );
}
