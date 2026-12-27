import { useQuery } from "@tanstack/react-query";
import { compareText } from "@zack/i18n";
import { type ReactNode, useMemo, useState } from "react";
import type { TaskField } from "../fields/data";
import { FieldFilters } from "../fields/FieldFilters";
import { noFieldSearch } from "../fields/filters";
import { useLanguage, useT } from "../i18n";
import { opQuery } from "../lib/api";
import { useActors, useMe, useProjects } from "../shell/data";
import {
  priorityKey,
  statusKey,
  tierKey,
  weightFilterHintKey,
  weightKey,
} from "../tasks/labels";
import { type Priority, tiers, type Weight } from "../tasks/model";
import { cx } from "../ui/cx";
import { IconArrowUp, IconCheck, IconChevron } from "../ui/icons";
import { Menu, type MenuEntry, Popover } from "../ui/Menu";
import { barChip, barChipIdle, barChipOn, Toolbar } from "../ui/Toolbar";
import {
  type AlleSearch,
  NOBODY,
  type Origin,
  originKey,
  origins,
  type Sort,
  type StatusFilter,
  sortKey,
  sorts,
} from "./filters";

const select =
  "well select-field h-10 w-full rounded-control px-3 text-body text-text outline-none focus-visible:outline-solid max-sm:h-11 max-sm:text-[16px] pointer-coarse:h-11";

const statusOptions: StatusFilter[] = [
  "todo",
  "doing",
  "review",
  "backlog",
  "draft",
  "done",
  "trash",
  "alle",
];

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    // biome-ignore lint/a11y/noLabelWithoutControl: wraps the select it is given
    <label className="flex flex-col gap-1.5 text-meta font-medium text-text-2">
      {label}
      {children}
    </label>
  );
}

/** The keys of a search that count as "a filter is on" (not the order). */
const filterKeys = [
  "projekt",
  "ebene",
  "gewicht",
  "prio",
  "status",
  "tag",
  "urheber",
  "blockiert",
] as const satisfies readonly (keyof AlleSearch)[];

/** Custom fields to sort by; choosing the current one turns it around. */
const fieldSorts = (
  fields: TaskField[],
  search: AlleSearch,
  onChange: (patch: Partial<AlleSearch>) => void,
): MenuEntry[] =>
  [...new Set(fields.map(({ name }) => name))].map((name, index) => {
    const on = search.feldsort === name;
    return {
      id: `field:${index}`,
      label: name,
      icon: on ? (
        <IconArrowUp
          size={14}
          className={search.absteigend ? "rotate-180" : undefined}
        />
      ) : undefined,
      onSelect: () =>
        onChange({
          ordnung: undefined,
          feldsort: name,
          absteigend: on && !search.absteigend ? true : undefined,
        }),
    };
  });

/**
 * One quiet row for every task list: "Meine" in one click, the order, and a
 * "Filter" button that holds the rest (who, what state, who made it, project,
 * weight, priority, tag). Three controls, always the same three.
 *
 * Used by /alle (the values live in the URL) and by a project's task list
 * (`showProject` off: the project is fixed). The caller keeps the values.
 */
export function FilterBar({
  search,
  onChange,
  showStatus,
  showProject = true,
  showSort = true,
  fields = [],
  leading,
}: {
  search: AlleSearch;
  onChange: (patch: Partial<AlleSearch>) => void;
  /** A view that shows statuses itself (board columns) hides the state choice. */
  showStatus: boolean;
  /** Off where the project is fixed (a project's own list). */
  showProject?: boolean;
  /** Off where the view sorts itself (table headers). */
  showSort?: boolean;
  /** The custom fields of the project this list is about. */
  fields?: TaskField[];
  /** What comes first in the same row: the page's own view menu. */
  leading?: ReactNode;
}) {
  const t = useT();
  const language = useLanguage();
  const actors = useActors();
  const me = useMe();
  const projects = useProjects();
  const [open, setOpen] = useState(false);
  const all = useQuery(opQuery("task.list", { limit: 500 })).data;
  const tags = useMemo(() => {
    const found = new Set(all?.flatMap((task) => task.tags) ?? []);
    if (search.tag) found.add(search.tag);
    return [...found].sort((a, b) => compareText(language, a, b));
  }, [all, language, search.tag]);

  const mine = search.wer === me.handle;
  const count =
    filterKeys.filter((key) => search[key] !== undefined).length +
    (search.wer && !mine ? 1 : 0) +
    Object.keys(search.felder ?? {}).length;
  const order = search.ordnung ?? "prio";
  const orderLabel =
    search.feldsort === undefined
      ? t(sortKey[order])
      : t(search.absteigend ? "fields.sortDown" : "fields.sortUp", {
          field: search.feldsort,
        });
  const reset = () =>
    onChange({
      wer: undefined,
      projekt: undefined,
      ebene: undefined,
      gewicht: undefined,
      prio: undefined,
      status: undefined,
      tag: undefined,
      urheber: undefined,
      blockiert: undefined,
      ordnung: undefined,
      ...noFieldSearch,
    });

  return (
    <Toolbar>
      {leading}
      <button
        type="button"
        aria-pressed={mine}
        onClick={() => onChange({ wer: mine ? undefined : me.handle })}
        className={cx(barChip, mine ? barChipOn : barChipIdle)}
      >
        {t("webViews.mine")}
      </button>

      {showSort && (
        <Menu
          align="start"
          label={t("webViews.sortAria", { order: orderLabel })}
          trigger={
            <button type="button" className={cx(barChip, barChipIdle, "pr-3")}>
              <span className="max-sm:hidden">
                {t("webViews.sortBy", { order: orderLabel })}
              </span>
              <span className="sm:hidden">{orderLabel}</span>
              <IconChevron
                size={12}
                className="shrink-0 rotate-90 opacity-60"
              />
            </button>
          }
          items={[
            ...sorts.map((sort: Sort) => ({
              label: t(sortKey[sort]),
              icon:
                order === sort && !search.feldsort ? (
                  <IconCheck size={14} />
                ) : undefined,
              onSelect: () =>
                onChange({
                  ordnung: sort === "prio" ? undefined : sort,
                  feldsort: undefined,
                  absteigend: undefined,
                }),
            })),
            ...fieldSorts(fields, search, onChange),
          ]}
        />
      )}

      <Popover
        open={open}
        onOpenChange={setOpen}
        align="start"
        className="max-h-(--available-height) w-[min(320px,calc(100vw-32px))] overflow-y-auto p-4"
        trigger={
          <button
            type="button"
            className={cx(barChip, count > 0 ? barChipOn : barChipIdle, "pr-3")}
          >
            {t("webViews.filter")}
            {count > 0 && (
              <span className="tabular rounded-full bg-fill-3 px-1.5 text-[12px]">
                {count}
              </span>
            )}
            <IconChevron size={12} className="shrink-0 rotate-90 opacity-60" />
          </button>
        }
      >
        <div className="flex flex-col gap-3.5">
          <Field label={t("webViews.show")}>
            <select
              className={select}
              value={search.blockiert ? "blockiert" : (search.status ?? "")}
              onChange={(event) => {
                const value = event.target.value;
                onChange(
                  value === "blockiert"
                    ? { blockiert: true, status: undefined }
                    : {
                        blockiert: undefined,
                        status: (value || undefined) as
                          | StatusFilter
                          | undefined,
                      },
                );
              }}
            >
              <option value="">{t("webViews.allOpen")}</option>
              <option value="blockiert">{t("webViews.blocked")}</option>
              {showStatus &&
                statusOptions.map((status) => (
                  <option key={status} value={status}>
                    {status === "alle"
                      ? t("webViews.includeDone")
                      : t(statusKey[status])}
                  </option>
                ))}
            </select>
          </Field>
          <Field label={t("webViews.createdBy")}>
            <select
              className={select}
              value={search.urheber ?? ""}
              onChange={(event) =>
                onChange({
                  urheber: (event.target.value || undefined) as
                    | Origin
                    | undefined,
                })
              }
            >
              <option value="">{t("webViews.anyone")}</option>
              {origins.map((origin) => (
                <option key={origin} value={origin}>
                  {t(originKey[origin])}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t("webViews.assignee")}>
            <select
              className={select}
              value={
                actors.byHandle.get(search.wer ?? "")?.handle ??
                search.wer ??
                ""
              }
              onChange={(event) =>
                onChange({ wer: event.target.value || undefined })
              }
            >
              <option value="">{t("webViews.anyone")}</option>
              <option value={NOBODY}>{t("webViews.nobody")}</option>
              <optgroup label={t("labels.people")}>
                {actors.humans.map((actor) => (
                  <option key={actor.id} value={actor.handle}>
                    {actor.handle === me.handle
                      ? t("webViews.meSuffix", { name: actor.name })
                      : actor.name}
                  </option>
                ))}
              </optgroup>
              <optgroup label={t("labels.agents")}>
                {actors.agents.map((actor) => (
                  <option key={actor.id} value={actor.handle}>
                    {actor.handle}
                  </option>
                ))}
              </optgroup>
            </select>
          </Field>
          {showProject && (
            <Field label={t("labels.fieldProject")}>
              <select
                className={select}
                value={
                  search.projekt ??
                  (search.ebene ? `ebene:${search.ebene}` : "")
                }
                onChange={(event) => {
                  const value = event.target.value;
                  onChange({
                    ...noFieldSearch,
                    ...(value.startsWith("ebene:")
                      ? {
                          ebene: value.slice(6) as AlleSearch["ebene"],
                          projekt: undefined,
                        }
                      : { projekt: value || undefined, ebene: undefined }),
                  });
                }}
              >
                <option value="">{t("webViews.anyone")}</option>
                {tiers.map((tier) => (
                  <optgroup key={tier} label={t(tierKey[tier])}>
                    <option value={`ebene:${tier}`}>
                      {t("webViews.allInTier", { tier: t(tierKey[tier]) })}
                    </option>
                    {projects.tree(tier).flatMap((project) => [
                      <option key={project.slug} value={project.slug}>
                        {project.name}
                      </option>,
                      ...project.children.map((child) => (
                        <option key={child.slug} value={child.slug}>
                          {project.name} › {child.name}
                        </option>
                      )),
                    ])}
                  </optgroup>
                ))}
              </select>
            </Field>
          )}
          <div className="grid grid-cols-2 gap-3">
            <Field label={t("labels.fieldWeight")}>
              <select
                className={select}
                value={search.gewicht ?? ""}
                onChange={(event) =>
                  onChange({
                    gewicht: (event.target.value || undefined) as
                      | Weight
                      | undefined,
                  })
                }
              >
                <option value="">{t("webViews.all")}</option>
                {(["big", "hard", "easy"] as Weight[]).map((weight) => (
                  <option key={weight} value={weight}>
                    {t(weightKey[weight])} · {t(weightFilterHintKey[weight])}
                  </option>
                ))}
              </select>
            </Field>
            <Field label={t("webViews.priority")}>
              <select
                className={select}
                value={search.prio ?? ""}
                onChange={(event) =>
                  onChange({
                    prio: (event.target.value || undefined) as
                      | Priority
                      | undefined,
                  })
                }
              >
                <option value="">{t("webViews.all")}</option>
                {(["high", "mid", "low"] as Priority[]).map((priority) => (
                  <option key={priority} value={priority}>
                    {t(priorityKey[priority])}
                  </option>
                ))}
              </select>
            </Field>
          </div>
          {tags.length > 0 && (
            <Field label={t("webViews.tag")}>
              <select
                className={select}
                value={search.tag ?? ""}
                onChange={(event) =>
                  onChange({ tag: event.target.value || undefined })
                }
              >
                <option value="">{t("webViews.all")}</option>
                {tags.map((tag) => (
                  <option key={tag} value={tag}>
                    #{tag}
                  </option>
                ))}
              </select>
            </Field>
          )}
          <FieldFilters
            fields={fields}
            value={search.felder}
            onChange={(felder) => onChange({ felder })}
          />
          <button
            type="button"
            disabled={
              count === 0 && !search.wer && !search.ordnung && !search.feldsort
            }
            onClick={() => {
              reset();
              setOpen(false);
            }}
            className="press h-9 self-start rounded-full px-3 text-meta font-medium text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid disabled:opacity-40 pointer-coarse:h-11"
          >
            {t("webViews.reset")}
          </button>
        </div>
      </Popover>
    </Toolbar>
  );
}
