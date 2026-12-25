import { type ReactNode, useState } from "react";
import { useT } from "../i18n";
import { cx } from "../ui/cx";
import { field as fieldStyle } from "../ui/Input";
import { IconClose } from "../ui/icons";
import type { TaskField } from "./data";
import { selectStyle } from "./FieldControl";
import {
  type FieldFilter,
  type FieldFilters as Filters,
  isRange,
} from "./filters";

const NOT_SET = "none";
const inputStyle = cx(
  fieldStyle,
  "h-10 min-w-0 rounded-control px-3 max-sm:h-11 max-sm:text-[16px] pointer-coarse:h-11",
);

/** Conditions on custom fields, one below the other, inside the filter popup. */
export function FieldFilters({
  fields,
  value = {},
  onChange,
}: {
  fields: TaskField[];
  value?: Filters;
  onChange: (value: Filters | undefined) => void;
}) {
  const t = useT();
  /** Chosen here, but without a condition yet. */
  const [added, setAdded] = useState<string[]>([]);
  if (!fields.length) return null;
  // Sub-projects may use the same name: one condition serves them all.
  const named = fields.filter(
    (field, index) => fields.findIndex((f) => f.name === field.name) === index,
  );
  const active = named.filter(
    ({ name }) => name in value || added.includes(name),
  );
  const rest = named.filter((field) => !active.includes(field));
  const set = (name: string, next: FieldFilter | undefined) => {
    const { [name]: _, ...others } = value;
    const filters = next === undefined ? others : { ...others, [name]: next };
    onChange(Object.keys(filters).length ? filters : undefined);
  };
  return (
    <fieldset className="flex min-w-0 flex-col gap-2.5">
      <legend className="mb-1.5 text-meta font-medium text-text-2">
        {t("fields.filterBy")}
      </legend>
      {active.map((field) => (
        <div key={field.id} className="flex flex-col gap-1.5">
          <div className="flex items-center justify-between gap-2 text-meta text-text-2">
            <span className="truncate">{field.name}</span>
            <button
              type="button"
              aria-label={t("fields.filterRemove", { field: field.name })}
              onClick={() => {
                setAdded(added.filter((name) => name !== field.name));
                if (field.name in value) set(field.name, undefined);
              }}
              className="press grid size-6 shrink-0 place-items-center rounded-full text-text-3 outline-none hover-fine:text-text focus-visible:outline-solid pointer-coarse:size-11"
            >
              <IconClose size={12} />
            </button>
          </div>
          <Condition
            field={field}
            value={value[field.name]}
            onChange={(next) => {
              // Keep the row while its condition is changed.
              if (!added.includes(field.name)) setAdded([...added, field.name]);
              set(field.name, next);
            }}
          />
        </div>
      ))}
      {rest.length > 0 && (
        <select
          aria-label={t("fields.filterAdd")}
          className={selectStyle}
          value=""
          onChange={(event) => setAdded([...added, event.target.value])}
        >
          <option value="">{t("fields.filterAdd")}</option>
          {rest.map((field) => (
            <option key={field.id} value={field.name}>
              {field.name}
            </option>
          ))}
        </select>
      )}
    </fieldset>
  );
}

function Condition({
  field,
  value,
  onChange,
}: {
  field: TaskField;
  value: FieldFilter | undefined;
  onChange: (value: FieldFilter | undefined) => void;
}) {
  const t = useT();
  const { name, kind } = field;
  if (kind === "checkbox")
    return (
      <Select
        name={name}
        value={value === undefined ? "" : value === true ? "true" : "false"}
        onChange={(next) => onChange(next ? next === "true" : undefined)}
      >
        <option value="true">{t("fields.ticked")}</option>
        <option value="false">{t("fields.notTicked")}</option>
      </Select>
    );
  if (kind === "choice")
    return (
      <Select
        name={name}
        value={
          value === undefined ? "" : value === null ? NOT_SET : `=${value}`
        }
        onChange={(next) =>
          onChange(next === NOT_SET ? null : next ? next.slice(1) : undefined)
        }
      >
        {field.choices?.map((choice) => (
          <option key={choice} value={`=${choice}`}>
            {choice}
          </option>
        ))}
        <option value={NOT_SET}>{t("fields.notSet")}</option>
      </Select>
    );
  if (kind === "text")
    return (
      <Typed
        label={name}
        type="text"
        placeholder={t("fields.contains")}
        value={typeof value === "string" ? value : ""}
        onCommit={(next) => onChange(next || undefined)}
      />
    );
  const range = isRange(value)
    ? value
    : value === undefined || value === null
      ? {}
      : { from: value as string | number, to: value as string | number };
  const edge = (side: "from" | "to") => (next: string) => {
    const merged = {
      ...range,
      [side]: next === "" ? undefined : kind === "number" ? Number(next) : next,
    };
    onChange(
      merged.from === undefined && merged.to === undefined ? undefined : merged,
    );
  };
  return (
    <div className="grid grid-cols-2 gap-2">
      <Typed
        label={t("fields.from", { field: name })}
        placeholder={t("fields.fromShort")}
        type={kind}
        value={String(range.from ?? "")}
        onCommit={edge("from")}
      />
      <Typed
        label={t("fields.to", { field: name })}
        placeholder={t("fields.toShort")}
        type={kind}
        value={String(range.to ?? "")}
        onCommit={edge("to")}
      />
    </div>
  );
}

function Select({
  name,
  value,
  onChange,
  children,
}: {
  name: string;
  value: string;
  onChange: (value: string) => void;
  children: ReactNode;
}) {
  const t = useT();
  return (
    <select
      aria-label={name}
      className={selectStyle}
      value={value}
      onChange={(event) => onChange(event.target.value)}
    >
      <option value="">{t("fields.anyValue")}</option>
      {children}
    </select>
  );
}

/** Typed text counts when the field is left or on Enter, not on every key. */
function Typed({
  label,
  type,
  value,
  placeholder,
  onCommit,
}: {
  label: string;
  type: "text" | "number" | "date";
  value: string;
  placeholder: string;
  onCommit: (value: string) => void;
}) {
  return (
    <input
      key={value}
      aria-label={label}
      type={type}
      step={type === "number" ? "any" : undefined}
      placeholder={placeholder}
      defaultValue={value}
      onBlur={(event) => {
        const next = event.target.value.trim();
        if (next !== value && !event.target.validity.badInput) onCommit(next);
      }}
      onKeyDown={(event) => {
        if (event.key === "Enter") event.currentTarget.blur();
      }}
      className={inputStyle}
    />
  );
}
