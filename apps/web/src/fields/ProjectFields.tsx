import { useQuery } from "@tanstack/react-query";
import { taskFieldLimits } from "@zack/core/task-field-limits";
import { type FormEvent, useId, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { ApiError, errorText, opQuery } from "../lib/api";
import { useTaskActions } from "../tasks/actions";
import type { Project } from "../tasks/model";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input } from "../ui/Input";
import {
  IconArchive,
  IconArrowUp,
  IconChevron,
  IconClose,
  IconMore,
  IconPencil,
  IconPlus,
} from "../ui/icons";
import { Menu, type MenuEntry } from "../ui/Menu";
import { type ChoiceRow, choiceChanges, choiceRows } from "./choices";
import {
  type FieldKind,
  fieldKinds,
  kindKey,
  type TaskField,
  useTaskFields,
} from "./data";
import { selectStyle } from "./FieldControl";
import { useGrouping } from "./GroupingSetting";

/** The way from a project's settings to its custom fields. */
export function ProjectFieldsButton({
  project,
  onOpen,
}: {
  project: Project;
  onOpen: () => void;
}) {
  const t = useT();
  const fields = useTaskFields([project.slug]);
  return (
    <button
      type="button"
      onClick={onOpen}
      className="press well flex h-11 w-full shrink-0 items-center gap-2 rounded-card px-3.5 text-body text-text outline-none focus-visible:outline-solid"
    >
      <span className="flex-1 text-left">{t("fields.title")}</span>
      {fields && (
        <span className="text-meta text-text-2">
          {t("fields.count", { count: fields.length })}
        </span>
      )}
      <IconChevron size={12} className="shrink-0 text-text-3" />
    </button>
  );
}

/** Everything about a project's custom fields: add, change, order, archive. */
export function ProjectFields({
  project,
  open,
  onOpenChange,
}: {
  project: Project;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const t = useT();
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("fields.titleOf", { project: project.name })}
      className="w-[min(560px,calc(100vw-32px))]"
    >
      {open && <FieldList project={project} />}
    </Dialog>
  );
}

function FieldList({ project }: { project: Project }) {
  const t = useT();
  const { run } = useTaskActions();
  const grouping = useGrouping(project);
  const { data } = useQuery(
    opQuery("field.list", { project: project.slug, archived: true }),
  );
  /** The field whose form is open; "new" is the form for another one. */
  const [editing, setEditing] = useState<string | null>(null);
  if (!data) return <div className="min-h-40" />;
  const active = data.filter((field) => !field.archivedAt);
  const archived = data.filter((field) => field.archivedAt);
  const ref = (field: TaskField) => ({
    project: project.slug,
    field: field.id,
  });
  const move = (field: TaskField, position: number) =>
    void run({
      name: "field.update",
      input: { ...ref(field), position },
      undoLabel: t("fields.changed"),
    }).catch(() => undefined);
  const items = (field: TaskField, index: number): MenuEntry[] => [
    {
      label: t("fields.edit"),
      icon: <IconPencil size={14} />,
      onSelect: () => setEditing(field.id),
    },
    ...(field.kind === "choice"
      ? [
          {
            label:
              grouping.id === field.id
                ? t("fields.groupStop")
                : t("fields.groupUse"),
            onSelect: () =>
              void grouping
                .set(grouping.id === field.id ? null : field.id)
                .catch(() => undefined),
          },
        ]
      : []),
    {
      label: t("fields.moveUp"),
      icon: <IconArrowUp size={14} />,
      disabled: index === 0,
      onSelect: () => move(field, index),
    },
    {
      label: t("fields.moveDown"),
      icon: <IconArrowUp size={14} className="rotate-180" />,
      disabled: index === active.length - 1,
      onSelect: () => move(field, index + 2),
    },
    "separator",
    {
      label: t("fields.archive"),
      icon: <IconArchive size={14} />,
      onSelect: () =>
        void run({
          name: "field.archive",
          input: ref(field),
          undoLabel: t("fields.archivedToast"),
        }).catch(() => undefined),
    },
  ];
  return (
    <div className="flex flex-col gap-4 px-6 pt-2 pb-6">
      <p className="text-meta text-text-2">{t("fields.hint")}</p>
      {active.length > 0 ? (
        <ul className="flex flex-col">
          {active.map((field, index) => (
            <li key={field.id} className="border-b border-line last:border-b-0">
              {editing === field.id ? (
                <FieldForm
                  project={project}
                  field={field}
                  onDone={() => setEditing(null)}
                />
              ) : (
                <div className="flex min-h-13 items-center gap-2 py-1.5">
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-body font-medium text-text">
                      {field.name}
                    </span>
                    <span className="block truncate text-meta text-text-2">
                      {field.choices?.join(", ") ?? t(kindKey[field.kind])}
                    </span>
                  </span>
                  <Menu
                    trigger={
                      <Button
                        variant="ghost"
                        square
                        aria-label={t("fields.actionsFor", {
                          name: field.name,
                        })}
                        icon={<IconMore size={16} />}
                      />
                    }
                    items={items(field, index)}
                  />
                </div>
              )}
            </li>
          ))}
        </ul>
      ) : (
        editing !== "new" && (
          <p className="text-body text-text-3">{t("fields.none")}</p>
        )
      )}
      {editing === "new" ? (
        <FieldForm project={project} onDone={() => setEditing(null)} />
      ) : (
        <Button
          variant="secondary"
          icon={<IconPlus size={14} />}
          className="self-start"
          disabled={active.length >= taskFieldLimits.fields}
          onClick={() => setEditing("new")}
        >
          {t("fields.add")}
        </Button>
      )}
      {archived.length > 0 && (
        <section className="flex flex-col gap-1 pt-1">
          <h3 className="text-meta font-medium text-text-2">
            {t("fields.archived")}
          </h3>
          <p className="text-meta text-text-3">{t("fields.archivedHint")}</p>
          <ul>
            {archived.map((field) => (
              <li key={field.id} className="flex min-h-11 items-center gap-2">
                <span className="min-w-0 flex-1 truncate text-body text-text-2">
                  {field.name}
                </span>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() =>
                    void run({
                      name: "field.restore",
                      input: ref(field),
                      undoLabel: t("fields.restoredToast"),
                    }).catch(() => undefined)
                  }
                >
                  {t("fields.restore")}
                </Button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

/** Adds a field, or changes the name and choices of one. */
function FieldForm({
  project,
  field,
  onDone,
}: {
  project: Project;
  field?: TaskField;
  onDone: () => void;
}) {
  const t = useT();
  const language = useLanguage();
  const { run } = useTaskActions();
  const id = useId();
  const [name, setName] = useState(field?.name ?? "");
  const [kind, setKind] = useState<FieldKind>(field?.kind ?? "text");
  const [rows, setRows] = useState<ChoiceRow[]>(() =>
    field?.choices ? choiceRows(field.choices) : [{ id: 0, name: "" }],
  );
  const [error, setError] = useState<string | null>(null);
  /** The server refused to drop choices that tasks still use. */
  const [inUse, setInUse] = useState(false);
  const [busy, setBusy] = useState(false);
  const edit = (change: () => void) => {
    change();
    setError(null);
    setInUse(false);
  };
  const addRow = () =>
    edit(() =>
      setRows([
        ...rows,
        { id: Math.max(-1, ...rows.map((row) => row.id)) + 1, name: "" },
      ]),
    );

  const save = async (event: FormEvent | null, clearRemoved = false) => {
    event?.preventDefault();
    const trimmed = name.trim();
    const list = choiceChanges(field?.choices ?? [], rows);
    if (!trimmed) return setError(t("fields.nameMissing"));
    if (kind === "choice" && !list.choices.length)
      return setError(t("fields.choicesMissing"));
    if (kind === "choice" && !list.distinct)
      return setError(t("fields.choicesDistinct"));
    setBusy(true);
    try {
      if (!field)
        await run({
          name: "field.add",
          input: {
            project: project.slug,
            name: trimmed,
            kind,
            ...(kind === "choice" ? { choices: list.choices } : {}),
          },
          undoLabel: t("fields.added"),
          inline: true,
        });
      else {
        const changes = {
          ...(trimmed !== field.name ? { newName: trimmed } : {}),
          ...(kind === "choice" ? list.changes : {}),
        };
        if (Object.keys(changes).length)
          await run({
            name: "field.update",
            input: {
              project: project.slug,
              field: field.id,
              ...changes,
              ...(clearRemoved ? { clearRemoved } : {}),
            },
            undoLabel: t("fields.changed"),
            inline: true,
          });
      }
      onDone();
    } catch (failure) {
      setError(errorText(failure, language));
      setInUse(
        failure instanceof ApiError &&
          failure.code === "conflict" &&
          list.removed.length > 0 &&
          / use a choice this removes /.test(failure.message),
      );
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      className="flex flex-col gap-3.5 py-3"
      onSubmit={(event) => void save(event)}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <label
          htmlFor={`${id}-name`}
          className="flex flex-col gap-1.5 text-meta font-medium text-text-2"
        >
          {t("fields.name")}
          <Input
            id={`${id}-name`}
            // biome-ignore lint/a11y/noAutofocus: opened on purpose by the user
            autoFocus
            value={name}
            maxLength={taskFieldLimits.name}
            placeholder={field ? undefined : t("fields.namePlaceholder")}
            onChange={(event) => edit(() => setName(event.target.value))}
          />
        </label>
        {!field && (
          <label
            htmlFor={`${id}-kind`}
            className="flex flex-col gap-1.5 text-meta font-medium text-text-2"
          >
            {t("fields.kind")}
            <select
              id={`${id}-kind`}
              className={`${selectStyle} h-11! rounded-card!`}
              value={kind}
              onChange={(event) =>
                edit(() => setKind(event.target.value as FieldKind))
              }
            >
              {fieldKinds.map((value) => (
                <option key={value} value={value}>
                  {t(kindKey[value])}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      {kind === "choice" && (
        <fieldset className="flex flex-col gap-1.5">
          <legend className="mb-1.5 text-meta font-medium text-text-2">
            {t("fields.choices")}
          </legend>
          {rows.map((row, index) => (
            <div key={row.id} className="flex items-center gap-1.5">
              <Input
                aria-label={t("fields.choiceNumber", { number: index + 1 })}
                // biome-ignore lint/a11y/noAutofocus: a line the user just asked for
                autoFocus={index > 0 && row.was === undefined}
                placeholder={t("fields.choiceNumber", { number: index + 1 })}
                value={row.name}
                maxLength={taskFieldLimits.choice}
                onChange={(event) =>
                  edit(() =>
                    setRows(
                      rows.map((other) =>
                        other === row
                          ? { ...row, name: event.target.value }
                          : other,
                      ),
                    ),
                  )
                }
                onKeyDown={(event) => {
                  // Enter in the last line opens the next one, as in a list.
                  if (event.key !== "Enter" || event.nativeEvent.isComposing)
                    return;
                  if (
                    index === rows.length - 1 &&
                    row.name.trim() &&
                    rows.length < taskFieldLimits.choices
                  ) {
                    event.preventDefault();
                    addRow();
                  }
                }}
              />
              <Button
                variant="ghost"
                square
                aria-label={t("fields.removeChoice", {
                  choice: row.name || String(index + 1),
                })}
                disabled={rows.length === 1}
                icon={<IconClose size={14} />}
                onClick={() =>
                  edit(() => setRows(rows.filter((other) => other !== row)))
                }
              />
            </div>
          ))}
          <Button
            size="sm"
            variant="ghost"
            className="self-start"
            icon={<IconPlus size={12} />}
            disabled={rows.length >= taskFieldLimits.choices}
            onClick={addRow}
          >
            {t("fields.addChoice")}
          </Button>
        </fieldset>
      )}
      {!field && (
        <p className="text-meta text-text-3">{t("fields.kindHint")}</p>
      )}
      <FieldMessage>{error}</FieldMessage>
      <div className="flex flex-wrap justify-end gap-2">
        <Button variant="ghost" onClick={onDone}>
          {t("webUi.cancel")}
        </Button>
        {inUse ? (
          <Button
            variant="secondary"
            disabled={busy}
            onClick={() => void save(null, true)}
          >
            {t("fields.clearAndSave")}
          </Button>
        ) : (
          <Button type="submit" variant="primary" disabled={busy}>
            {t(field ? "webTasks.save" : "fields.add")}
          </Button>
        )}
      </div>
    </form>
  );
}
