import { Command } from "cmdk";
import { type ReactNode, useMemo } from "react";
import { useActors, useMe, useProjects } from "../shell/data";
import { useShell } from "../shell/shell-state";
import { Avatar } from "../ui/Avatar";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { IconCheck, IconClose, WeightGlyph } from "../ui/icons";
import { MetalFill } from "../ui/Metal";
import { useTaskActions } from "./actions";
import {
  addDays,
  dueLabel,
  isoDate,
  type Priority,
  priorityLabel,
  type Side,
  sideLabel,
  type TaskCard,
  tierLabel,
  tiers,
  type Weight,
  weightHint,
  weightLabel,
} from "./model";

export type FieldKind =
  | "assignee"
  | "project"
  | "side"
  | "weight"
  | "priority"
  | "due";

export const fieldLabel: Record<FieldKind, string> = {
  assignee: "Wer",
  project: "Projekt",
  side: "Seite",
  weight: "Gewicht",
  priority: "Prio",
  due: "Fällig",
};
const pickerTitle: Record<FieldKind, string> = {
  assignee: "Zuweisen an",
  project: "Projekt wählen",
  side: "Seite wählen",
  weight: "Gewicht wählen",
  priority: "Priorität wählen",
  due: "Fällig am",
};

/** Sentinel for "no value"; cmdk needs string values. */
export const NONE = "__none";

export type PickerOption = {
  value: string;
  label: string;
  group?: string;
  icon?: ReactNode;
  hint?: string;
  keywords?: string[];
  disabled?: boolean;
  indent?: boolean;
};

/** The values a picker edits; a task or the composer's draft. */
export type PickerValues = {
  assignee?: string | null;
  project?: string | null;
  side?: Side | null;
  weight?: Weight;
  priority?: Priority;
  dueOn?: string | null;
};

const priorityIcon: Record<Priority, ReactNode> = {
  high: <MetalFill kind="gold" className="h-3 w-[3px] rounded-full" />,
  mid: <span className="h-2 w-[3px] rounded-full bg-text-2" />,
  low: <span className="h-1 w-[3px] rounded-full bg-text-3" />,
};

/** Options for one field, built from cached actors and projects. */
export function usePickerOptions(
  kind: FieldKind,
  values: PickerValues,
): PickerOption[] {
  const actors = useActors();
  const { tree, bySlug } = useProjects();
  const me = useMe();
  return useMemo(() => {
    switch (kind) {
      case "assignee": {
        const hard = values.weight === "hard";
        return [
          { value: NONE, label: "Niemand", keywords: ["niemand", "keiner"] },
          ...actors.humans.map((a) => ({
            value: a.handle,
            label: a.handle === me.handle ? `${a.name} (ich)` : a.name,
            group: "Menschen",
            keywords: [a.handle, a.name],
            icon: <Avatar actor={a} size="xs" />,
          })),
          ...actors.agents.map((a) => ({
            value: a.handle,
            label: a.handle,
            group: "Agents",
            keywords: [a.handle, a.name],
            icon: <Avatar actor={a} size="xs" />,
            disabled: hard,
            hint: hard ? "Schwer: nur Menschen" : undefined,
          })),
        ];
      }
      case "project":
        return [
          { value: NONE, label: "Kein Projekt" },
          ...tiers.flatMap((tier) =>
            tree(tier).flatMap((project) => [
              {
                value: project.slug,
                label: project.name,
                group: tierLabel[tier],
                keywords: [project.slug],
              },
              ...project.children.map((child) => ({
                value: child.slug,
                label: child.name,
                group: tierLabel[tier],
                keywords: [child.slug, project.name],
                indent: true,
              })),
            ]),
          ),
        ];
      case "side": {
        const product = values.project
          ? bySlug.get(values.project)?.tier === "produkt"
          : false;
        return (["sales", "produkt"] as const).map((side) => ({
          value: side,
          label: sideLabel[side],
          icon: (
            <MetalFill
              kind={side === "sales" ? "rose" : "gunmetal"}
              className="size-2 rounded-full"
            />
          ),
          disabled: !product,
          hint: product ? undefined : "Nur bei Produkten",
        }));
      }
      case "weight":
        return (["big", "hard", "easy"] as const).map((weight) => ({
          value: weight,
          label: weightLabel[weight],
          hint: weightHint[weight],
          icon: <WeightGlyph weight={weight} className="text-text-2" />,
        }));
      case "priority":
        return (["high", "mid", "low"] as const).map((priority) => ({
          value: priority,
          label: priorityLabel[priority],
          icon: (
            <span className="flex w-3 justify-center">
              {priorityIcon[priority]}
            </span>
          ),
        }));
      case "due": {
        const now = new Date();
        const monday = addDays(now, (8 - now.getDay()) % 7 || 7);
        const friday = addDays(now, (5 - now.getDay() + 7) % 7 || 7);
        const dates = [
          ["Heute", now],
          ["Morgen", addDays(now, 1)],
          ["Freitag", friday],
          ["Nächsten Montag", monday],
          ["In zwei Wochen", addDays(now, 14)],
        ] as const;
        return [
          ...dates.map(([label, date]) => ({
            value: isoDate(date),
            label,
            hint:
              dueLabel(isoDate(date), now) === label
                ? undefined
                : dueLabel(isoDate(date), now),
          })),
          { value: NONE, label: "Kein Datum" },
        ];
      }
    }
  }, [kind, values.weight, values.project, actors, tree, bySlug, me.handle]);
}

export function currentValue(kind: FieldKind, values: PickerValues): string {
  const value =
    kind === "due"
      ? values.dueOn
      : kind === "assignee"
        ? values.assignee
        : values[kind];
  return value ?? NONE;
}

/**
 * A filterable, keyboard-driven option list (cmdk). Type to filter, arrows
 * to move, Enter to choose. The due picker also accepts a typed date.
 */
export function PickerCommand({
  kind,
  values,
  onSelect,
  forward = false,
  className,
}: {
  kind: FieldKind;
  values: PickerValues;
  onSelect: (value: string | null) => void;
  /** Passing a task on: nobody is no option, and it starts on someone else. */
  forward?: boolean;
  className?: string;
}) {
  const me = useMe();
  const all = usePickerOptions(kind, values);
  const options = forward ? all.filter((o) => o.value !== NONE) : all;
  const current = currentValue(kind, values);
  const groups = [...new Set(options.map((o) => o.group))];
  // Assigning starts on the current assignee (or me), forwarding on the
  // first other human; "Niemand" is never where Enter lands by itself.
  const start =
    kind !== "assignee"
      ? undefined
      : forward
        ? options.find(
            (o) =>
              o.group === "Menschen" &&
              o.value !== current &&
              o.value !== me.handle,
          )
        : (options.find((o) => o.value === current && o.value !== NONE) ??
          options.find((o) => o.value === me.handle));
  return (
    <Command
      label={pickerTitle[kind]}
      loop
      defaultValue={start ? `${start.value} ${start.label}` : undefined}
      className={cx("flex flex-col", className)}
    >
      <Command.Input
        autoFocus
        placeholder={`${pickerTitle[kind]} …`}
        className="h-11 w-full border-b border-line bg-transparent px-4 text-body text-text outline-none placeholder:text-text-3"
      />
      <Command.List className="max-h-[min(360px,50vh)] scroll-py-1 overflow-y-auto p-1">
        <Command.Empty className="px-3 py-6 text-center text-meta text-text-2">
          Nichts gefunden.
        </Command.Empty>
        {groups.map((group) => (
          <Command.Group
            key={group ?? "none"}
            heading={group}
            className="[&_[cmdk-group-heading]]:px-3 [&_[cmdk-group-heading]]:pt-2.5 [&_[cmdk-group-heading]]:pb-1 [&_[cmdk-group-heading]]:text-eyebrow [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:uppercase [&_[cmdk-group-heading]]:text-text-3"
          >
            {options
              .filter((o) => o.group === group)
              .map((option) => (
                <Command.Item
                  key={option.value}
                  value={`${option.value} ${option.label}`}
                  keywords={option.keywords}
                  disabled={option.disabled}
                  onSelect={() =>
                    onSelect(option.value === NONE ? null : option.value)
                  }
                  className={cx(
                    "flex h-9 items-center gap-2.5 rounded-control px-3 text-meta text-text outline-none select-none data-[disabled=true]:opacity-40 data-[selected=true]:bg-white/[0.07]",
                    option.indent && "pl-7",
                  )}
                >
                  {option.icon && (
                    <span className="flex w-5 shrink-0 items-center justify-center">
                      {option.icon}
                    </span>
                  )}
                  <span className="flex-1 truncate">{option.label}</span>
                  {option.hint && (
                    <span className="shrink-0 text-[12px] text-text-2">
                      {option.hint}
                    </span>
                  )}
                  {option.value === current && (
                    <IconCheck size={14} className="shrink-0 text-text-2" />
                  )}
                </Command.Item>
              ))}
          </Command.Group>
        ))}
      </Command.List>
      {kind === "due" && (
        <label className="flex items-center gap-2 border-t border-line px-4 py-2.5 text-meta text-text-2">
          Datum
          <input
            type="date"
            defaultValue={values.dueOn ?? ""}
            onChange={(event) =>
              event.target.value && onSelect(event.target.value)
            }
            className="ml-auto rounded-control border border-line bg-raised px-2 py-1 text-meta text-text outline-none [color-scheme:dark] focus:border-white/25"
          />
        </label>
      )}
    </Command>
  );
}

/** Applies a picked value to a task through the matching op. */
export function useApplyField() {
  const actions = useTaskActions();
  return (
    kind: FieldKind,
    task: Pick<TaskCard, "num" | "title">,
    value: string | null,
  ) => {
    const quiet = (promise: Promise<unknown>) =>
      void promise.catch(() => undefined);
    switch (kind) {
      case "assignee":
        return void actions.assign(task, value);
      case "project":
        return quiet(
          actions.update(
            task,
            { project: value },
            { undoLabel: "Projekt geändert" },
          ),
        );
      case "side":
        return quiet(
          actions.update(
            task,
            { side: value as Side | null },
            { undoLabel: "Seite geändert" },
          ),
        );
      case "weight":
        return quiet(
          actions.update(
            task,
            { weight: value as Weight },
            { undoLabel: "Gewicht geändert" },
          ),
        );
      case "priority":
        return quiet(
          actions.update(
            task,
            { priority: value as Priority },
            { undoLabel: "Priorität geändert" },
          ),
        );
      case "due":
        return quiet(
          actions.update(
            task,
            { dueOn: value },
            { undoLabel: "Fälligkeit geändert" },
          ),
        );
    }
  };
}

/**
 * The picker that list shortcuts (A, P, #) open: a small command bar for the
 * selected task. Not animated, because it is opened by keyboard.
 */
export function QuickPicker() {
  const { picker, closePicker } = useShell();
  const apply = useApplyField();
  const task = picker?.task;
  return (
    <Dialog
      open={!!picker}
      onOpenChange={(open) => !open && closePicker()}
      title={picker ? pickerTitle[picker.kind] : "Auswahl"}
      hideTitle
      animated={false}
      placement="top"
      className="w-[min(480px,calc(100vw-32px))] overflow-hidden"
    >
      {picker && task && (
        <>
          <div className="flex items-center gap-2 px-4 pt-3 text-[12px] text-text-2">
            <span className="shrink-0 font-mono whitespace-nowrap text-text-3">
              Z-{task.num}
            </span>
            <span className="truncate">{task.title}</span>
            <button
              type="button"
              aria-label="Schließen"
              onClick={closePicker}
              className="ml-auto rounded-control p-1 text-text-3 hover-fine:text-text"
            >
              <IconClose size={14} />
            </button>
          </div>
          <PickerCommand
            kind={picker.kind}
            values={{ ...task, dueOn: task.dueOn }}
            onSelect={(value) => {
              apply(picker.kind, task, value);
              closePicker();
            }}
          />
        </>
      )}
    </Dialog>
  );
}
