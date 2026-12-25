import { useState } from "react";
import { useLanguage, useT } from "../i18n";
import { useTaskActions } from "../tasks/actions";
import type { TaskDetail } from "../tasks/model";
import { Button } from "../ui/Button";
import { FieldChip } from "../ui/Chip";
import { IconCheck, IconPlus } from "../ui/icons";
import { Menu, Popover } from "../ui/Menu";
import {
  type FieldValue,
  fieldText,
  isSet,
  type TaskField,
  useTaskFields,
} from "./data";
import { FieldControl } from "./FieldControl";

const touch =
  "max-sm:h-11! max-sm:pr-4 max-sm:pl-3 max-sm:text-body pointer-coarse:h-11!";

/**
 * The custom fields of a task beside the built-in ones: a chip per value,
 * and one quiet chip that offers the fields still empty.
 */
export function TaskFields({ task }: { task: TaskDetail }) {
  const t = useT();
  const actions = useTaskActions();
  const fields = useTaskFields([task.project]);
  const [editing, setEditing] = useState<string | null>(null);
  if (!fields?.length) return null;
  const values = task.customFields ?? {};
  const save = (field: TaskField, value: FieldValue) => {
    setEditing(null);
    if ((values[field.name] ?? null) === value) return;
    void actions
      .run({
        task,
        name: "task.update",
        input: { id: task.num, customFields: { [field.name]: value } },
        patch: { customFields: { ...values, [field.name]: value } },
        undoLabel: t(
          value === null ? "fields.valueCleared" : "fields.valueChanged",
          { field: field.name },
        ),
      })
      .catch(() => undefined);
  };
  const shown = fields.filter(
    ({ name }) => isSet(values[name]) || name === editing,
  );
  const empty = fields.filter((field) => !shown.includes(field));
  return (
    <>
      {shown.map((field) => (
        <ValueChip
          key={field.id}
          field={field}
          value={values[field.name] ?? null}
          open={editing === field.name}
          onOpenChange={(open) => setEditing(open ? field.name : null)}
          onSave={(value) => save(field, value)}
        />
      ))}
      {empty.length > 0 && (
        <Menu
          align="start"
          items={empty.map((field) => ({
            id: field.id,
            label: field.name,
            onSelect: () =>
              field.kind === "checkbox"
                ? save(field, true)
                : setEditing(field.name),
          }))}
          trigger={
            <FieldChip
              label={t("fields.setField")}
              icon={<IconPlus size={12} />}
              className={touch}
            />
          }
        />
      )}
    </>
  );
}

function ValueChip({
  field,
  value,
  open,
  onOpenChange,
  onSave,
}: {
  field: TaskField;
  value: FieldValue;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSave: (value: FieldValue) => void;
}) {
  const t = useT();
  const language = useLanguage();
  const chip = (
    <FieldChip
      label={field.name}
      value={
        !isSet(value) ? null : field.kind === "checkbox" ? (
          field.name
        ) : (
          <>
            <span className="text-text-3">{field.name}</span>{" "}
            {fieldText(field, value, language)}
          </>
        )
      }
      icon={field.kind === "checkbox" ? <IconCheck size={14} /> : undefined}
      className={touch}
    />
  );
  const clear = {
    id: "clear",
    label: t("fields.clear"),
    onSelect: () => onSave(null),
  };
  if (field.kind === "choice" || field.kind === "checkbox")
    return (
      <Menu
        align="start"
        open={open}
        onOpenChange={onOpenChange}
        trigger={chip}
        items={[
          ...(field.choices ?? []).map((choice) => ({
            id: `choice:${choice}`,
            label: choice,
            icon: choice === value ? <IconCheck size={14} /> : undefined,
            onSelect: () => onSave(choice),
          })),
          ...(isSet(value)
            ? field.kind === "choice"
              ? (["separator", clear] as const)
              : [clear]
            : []),
        ]}
      />
    );
  return (
    <Popover
      open={open}
      onOpenChange={onOpenChange}
      className="w-72 p-3"
      trigger={chip}
    >
      <ValueForm field={field} value={value} onSave={onSave} />
    </Popover>
  );
}

/** Text, number or date: typed, then saved with Enter or the button. */
function ValueForm({
  field,
  value,
  onSave,
}: {
  field: TaskField;
  value: FieldValue;
  onSave: (value: FieldValue) => void;
}) {
  const t = useT();
  const [draft, setDraft] = useState(value);
  return (
    <form
      className="flex flex-col gap-2.5"
      onSubmit={(event) => {
        event.preventDefault();
        onSave(typeof draft === "string" ? draft.trim() || null : draft);
      }}
    >
      <p className="truncate text-meta font-medium text-text-2">{field.name}</p>
      <FieldControl field={field} value={draft} onChange={setDraft} autoFocus />
      <div className="flex justify-end gap-2">
        {isSet(value) && (
          <Button size="sm" variant="ghost" onClick={() => onSave(null)}>
            {t("fields.clear")}
          </Button>
        )}
        <Button size="sm" type="submit" variant="primary">
          {t("webTasks.save")}
        </Button>
      </div>
    </form>
  );
}
