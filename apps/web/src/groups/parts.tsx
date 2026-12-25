import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { cx } from "../ui/cx";
import { Input } from "../ui/Input";
import { IconCheck, IconChevron, IconSearch } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { IconEye, IconLock } from "./icons";
import {
  asksFirst,
  type Choice,
  everyoneOf,
  follows,
  type Group,
  hiddenFrom,
  isAlone,
  isOpen,
  levelKey,
  levelOf,
  levelsFor,
  type Overview,
  type ProjectRow,
  ruleText,
  sideEffects,
} from "./model";
import { type LevelQuestion, SetLevels } from "./SetLevels";
import { saidNo } from "./second-yes";

export function useChange<I, O>(mutationFn: (input: I) => Promise<O>) {
  const queries = useQueryClient();
  return useMutation({
    mutationFn,
    onSettled: () => queries.invalidateQueries({ queryKey: ["op"] }),
  });
}

/** Everyone is built in and has its name in the reader's language. */
export function useGroupName() {
  const t = useT();
  return (group: { name: string; builtIn?: boolean }) =>
    group.builtIn ? t("groups.everyone") : group.name;
}

/**
 * Sets what a group may do in one project or several, all or none. Asks first
 * when that changes something for others; `question` is the dialog for it.
 * Showing a project to Everyone is asked by the server (second-yes.ts).
 */
export function useSetLevel(
  overview: Overview,
  /** The settings of the parent are not in the overview. */
  parentUnknown = false,
) {
  const t = useT();
  const [asked, setAsked] = useState<LevelQuestion & { done?: () => void }>();
  const [asking, setAsking] = useState(false);
  const change = useChange(
    ({
      group,
      rows,
      level,
    }: {
      group: Group;
      rows: ProjectRow[];
      level: Choice;
    }) =>
      op("group.project", {
        group: group.id,
        project: rows[0].slug,
        ...(rows.length > 1
          ? { more: rows.slice(1).map(({ slug }) => slug) }
          : {}),
        level,
        ...(level === "parent" ? { everyGroup: true } : { keepOthers: true }),
      }),
  );
  const run = (
    group: Group,
    rows: ProjectRow[],
    level: Choice,
    split: ProjectRow[],
    done?: () => void,
  ) =>
    change.mutate(
      { group, rows, level },
      {
        onSuccess: ({ lostAccess }) => {
          done?.();
          // Asked before with their names, except where the parent is unknown.
          if (parentUnknown && lostAccess.length)
            return toast(
              t("groups.lostAccess", {
                groups: lostAccess
                  .map((name) =>
                    name === "Everyone" ? t("groups.everyone") : name,
                  )
                  .join(", "),
              }),
            );
          if (split.length)
            toast(
              t("groups.splitDone", {
                count: split.length,
                project: split[0].name,
              }),
            );
        },
        onError: (error) => !saidNo(error) && toast.error(errorText(error)),
      },
    );
  return {
    busy: change.isPending,
    set: (
      group: Group,
      rows: ProjectRow[],
      level: Choice,
      done?: () => void,
    ) => {
      if (!rows.length || change.isPending) return;
      const known = sideEffects(overview, group, rows, level);
      const effects =
        parentUnknown && level === "parent"
          ? { lost: [], gained: [], people: [], split: [] }
          : known;
      const opens =
        group.builtIn &&
        level !== "none" &&
        level !== "parent" &&
        rows.some((row) => !isOpen(row, overview));
      if (opens || (level !== "parent" && !asksFirst(effects, group, level)))
        return run(group, rows, level, effects.split, done);
      setAsked({ ...effects, group, rows, level, done });
      setAsking(true);
    },
    question: (
      <SetLevels
        open={asking}
        question={asked}
        overview={overview}
        answer={(yes) => {
          setAsking(false);
          if (yes && asked)
            run(asked.group, asked.rows, asked.level, [], asked.done);
        }}
      />
    ),
  };
}

export function SearchField({
  label,
  value,
  onChange,
  className,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  className?: string;
}) {
  return (
    <div className={cx("relative min-w-0", className)}>
      <IconSearch
        size={15}
        className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-text-2"
      />
      <Input
        type="search"
        aria-label={label}
        placeholder={label}
        autoComplete="off"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Escape" || !value) return;
          // Empties the field first; the next Escape closes the window.
          event.preventDefault();
          event.stopPropagation();
          onChange("");
        }}
        className="h-10 pl-9 pointer-coarse:h-12"
      />
    </div>
  );
}

/**
 * Who sees a project: what Everyone may do, or from whom it is hidden.
 * Nothing while there is nobody it could be hidden from.
 */
export function Visibility({
  row,
  overview,
}: {
  row: ProjectRow;
  overview: Overview;
}) {
  const t = useT();
  const everyone = everyoneOf(overview);
  if (everyone && isOpen(row, overview))
    return (
      <Sign icon={<IconEye />} quiet>
        {t(ruleText.open, { level: t(levelKey[levelOf(everyone, row)]) })}
      </Sign>
    );
  if (isAlone(overview)) return null;
  const names = hiddenFrom(row, overview).map(({ name }) => name);
  const shown = names.slice(0, 2).join(", ");
  const shared = overview.groups.some(
    (group) => levelOf(group, row) !== "none",
  );
  return (
    <Sign icon={<IconLock />} title={names.join(", ")}>
      {!shared
        ? t("groups.unshared")
        : !names.length
          ? t("groups.hiddenNobody")
          : names.length > 3
            ? t("groups.hiddenFromMore", {
                names: shown,
                count: names.length - 2,
              })
            : t("groups.hiddenFrom", { names: names.join(", ") })}
    </Sign>
  );
}

/** Below a subproject that has the settings of its parent. */
export function Follows({
  row,
  overview,
}: {
  row: ProjectRow;
  overview: Overview;
}) {
  const t = useT();
  const parent = overview.projects.find(({ slug }) => slug === row.parent);
  // Alone, only what somebody was given is worth a line.
  const quiet =
    isAlone(overview) &&
    overview.groups.every((group) => levelOf(group, row) === "none");
  return follows(row) && parent && !quiet ? (
    <span className="block max-w-full truncate text-meta text-text-2">
      {t("groups.asParent", { project: parent.name })}
    </span>
  ) : null;
}

export function Sign({
  icon,
  quiet = false,
  title,
  children,
}: {
  icon: ReactNode;
  quiet?: boolean;
  title?: string;
  children: ReactNode;
}) {
  return (
    <span
      title={title}
      className={cx(
        "flex max-w-full min-w-0 items-center gap-1.5 text-meta",
        quiet ? "text-text-2" : "text-bernstein",
      )}
    >
      {icon}
      <span className="min-w-0 truncate">{children}</span>
    </span>
  );
}

/** One cell: what this group may do here. Quiet when it comes from above. */
export function LevelMenu({
  group,
  row,
  overview,
  withGroup = false,
  disabled,
  mayOpen = true,
  onChange,
}: {
  group: Group;
  row: ProjectRow;
  overview: Overview;
  withGroup?: boolean;
  disabled: boolean;
  /** May show the project to Everyone: the workspace owner. */
  mayOpen?: boolean;
  onChange: (level: Choice) => void;
}) {
  const t = useT();
  const groupName = useGroupName();
  const level = levelOf(group, row);
  const same = follows(row);
  const parent = overview.projects.find(({ slug }) => slug === row.parent);
  const asParent = t("groups.asParent", { project: parent?.name ?? "" });
  const check = <IconCheck size={14} />;
  const choices = levelsFor(group, level, mayOpen);
  if (!parent && choices.every((value) => value === level))
    return (
      <span className="px-2.5 text-meta whitespace-nowrap text-text-2">
        {t(levelKey[level])}
      </span>
    );
  return (
    <Menu
      align="end"
      label={t("groups.levelFor", {
        group: groupName(group),
        project: row.name,
        level: same ? `${t(levelKey[level])}, ${asParent}` : t(levelKey[level]),
      })}
      trigger={
        <button
          type="button"
          disabled={disabled}
          className={cx(
            "press inline-flex h-9 max-w-full items-center gap-1.5 rounded-full px-2.5 text-meta outline-none transition-colors duration-150 hover-fine:bg-fill-2 focus-visible:outline-solid data-[popup-open]:bg-fill-2 pointer-coarse:h-11",
            withGroup && "bg-fill-1 shadow-[inset_0_0_0_1px_var(--color-line)]",
            level !== "none" && !same ? "font-medium text-text" : "text-text-2",
          )}
        >
          {withGroup && (
            <span className="max-w-40 truncate font-normal text-text-2">
              {groupName(group)}
            </span>
          )}
          <span className="whitespace-nowrap">{t(levelKey[level])}</span>
          <IconChevron size={14} className="shrink-0 rotate-90 text-text-2" />
        </button>
      }
      items={[
        ...(parent
          ? [
              {
                id: "parent",
                label: asParent,
                icon: same ? check : undefined,
                onSelect: () => !same && onChange("parent"),
              },
              "separator" as const,
            ]
          : []),
        ...choices.map((value) => ({
          id: value,
          label: t(levelKey[value]),
          icon: value === level && !same ? check : undefined,
          onSelect: () => (value !== level || same) && onChange(value),
        })),
      ]}
    />
  );
}
