import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { cx } from "../ui/cx";
import { Input } from "../ui/Input";
import { IconCheck, IconChevron, IconSearch } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { IconEye, IconLock } from "./icons";
import {
  type Group,
  groupsQuery,
  hiddenFrom,
  type Level,
  levelKey,
  levelOf,
  levels,
  type Overview,
  type ProjectRow,
  ruleText,
  sideEffects,
} from "./model";
import { saidNo } from "./second-yes";

export function useChange<I>(mutationFn: (input: I) => Promise<unknown>) {
  const queries = useQueryClient();
  return useMutation({
    mutationFn,
    onSettled: () => queries.invalidateQueries({ queryKey: ["op"] }),
  });
}

/** Sets what a group may do in one project or several; opening one asks. */
export function useSetLevel() {
  const t = useT();
  const { data } = useQuery(groupsQuery);
  const change = useChange(
    ({
      group,
      rows,
      level,
    }: {
      group: Group;
      rows: ProjectRow[];
      level: Level;
    }) =>
      op("group.project", {
        group: group.id,
        project: rows[0].slug,
        ...(rows.length > 1
          ? { more: rows.slice(1).map(({ slug }) => slug) }
          : {}),
        level,
        keepOthers: true,
      }),
  );
  return {
    busy: change.isPending,
    set: (
      group: Group,
      rows: ProjectRow[],
      level: Level,
      done?: () => void,
    ) => {
      if (!rows.length || change.isPending) return;
      const [alone] =
        data && rows.length === 1
          ? sideEffects(data, group, rows, level).split
          : [];
      change.mutate(
        { group, rows, level },
        {
          onSuccess: () => {
            done?.();
            if (alone) toast(t("groups.splitOne", { project: alone.name }));
            const closed =
              level === "none" ? [] : rows.filter((row) => !row.rule);
            if (closed.length === 1)
              toast(
                t("groups.closed", {
                  project: closed[0].name,
                  group: group.name,
                }),
              );
            else if (closed.length)
              toast(
                t("groups.closedMany", {
                  count: closed.length,
                  group: group.name,
                }),
              );
          },
          onError: (error) => !saidNo(error) && toast.error(errorText(error)),
        },
      );
    },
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

/** Who sees a project, in a word with its sign, and from whom it is hidden. */
export function Visibility({
  row,
  overview,
}: {
  row: ProjectRow;
  overview: Overview;
}) {
  const t = useT();
  if (!row.rule)
    return (
      <Sign icon={<IconEye />} quiet>
        {t(ruleText.open)}
      </Sign>
    );
  const names = hiddenFrom(row, overview).map(({ name }) => name);
  const shown = names.slice(0, 2).join(", ");
  return (
    <Sign icon={<IconLock />} title={names.join(", ")}>
      {!names.length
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
  withGroup = false,
  disabled,
  onChange,
}: {
  group: Group;
  row: ProjectRow;
  withGroup?: boolean;
  disabled: boolean;
  onChange: (level: Level) => void;
}) {
  const t = useT();
  const level = levelOf(group, row);
  const own = row.rule === row.slug;
  // An open project has no level per group: everyone may see and change it.
  const label = t(row.rule ? levelKey[level] : "groups.levelUnset");
  return (
    <Menu
      align="end"
      label={t("groups.levelFor", {
        group: group.name,
        project: row.name,
        level: label,
      })}
      trigger={
        <button
          type="button"
          disabled={disabled}
          className={cx(
            "press inline-flex h-9 max-w-full items-center gap-1.5 rounded-full px-2.5 text-meta outline-none transition-colors duration-150 hover-fine:bg-fill-2 focus-visible:outline-solid data-[popup-open]:bg-fill-2 pointer-coarse:h-11",
            withGroup && "bg-fill-1 shadow-[inset_0_0_0_1px_var(--color-line)]",
            level !== "none" && own ? "font-medium text-text" : "text-text-2",
          )}
        >
          {withGroup && (
            <span className="max-w-40 truncate font-normal text-text-2">
              {group.name}
            </span>
          )}
          <span className="whitespace-nowrap">{label}</span>
          <IconChevron size={14} className="shrink-0 rotate-90 text-text-2" />
        </button>
      }
      items={levels.map((value) => ({
        label: t(levelKey[value]),
        icon: value === level && own ? <IconCheck size={14} /> : undefined,
        onSelect: () => onChange(value),
      }))}
    />
  );
}
