import { useQuery } from "@tanstack/react-query";
import { Command } from "cmdk";
import { type ReactNode, useMemo, useState } from "react";
import { opQuery } from "../lib/api";
import { useActors, useMe, useProjects } from "../shell/data";
import {
  type Priority,
  priorityLabel,
  statusLabel,
  tierLabel,
  tiers,
  type Weight,
  weightHint,
  weightLabel,
} from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { cx } from "../ui/cx";
import { IconCheck, IconChevron } from "../ui/icons";
import { listHeading, listItem, Popover } from "../ui/Menu";
import { type AlleSearch, NOBODY, type StatusFilter } from "./filters";

type Option = {
  value: string;
  label: string;
  group?: string;
  icon?: ReactNode;
  hint?: string;
};

/** A quiet chip that opens a filterable list; the first entry clears it. */
function FilterChip({
  label,
  value,
  options,
  onChange,
  icon,
  searchable = false,
  allLabel = "Alle",
}: {
  label: string;
  /** The "no filter" row; say what it really shows. */
  allLabel?: string;
  value?: string;
  options: Option[];
  onChange: (value: string | undefined) => void;
  icon?: ReactNode;
  searchable?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const current = options.find((option) => option.value === value);
  const groups = [...new Set(options.map((option) => option.group))];
  const choose = (next: string | undefined) => {
    setOpen(false);
    onChange(next);
  };
  return (
    <Popover
      open={open}
      onOpenChange={setOpen}
      className="w-[272px] overflow-hidden"
      trigger={
        <button
          type="button"
          className={cx(
            "press inline-flex h-8 max-w-56 shrink-0 items-center gap-1.5 rounded-full pr-2.5 pl-3 text-meta font-medium whitespace-nowrap outline-none transition-[background-color,box-shadow,color] duration-150 focus-visible:outline-solid max-sm:h-11 max-sm:pr-3 max-sm:pl-3.5 max-sm:text-body pointer-coarse:h-11 pointer-coarse:pr-3 pointer-coarse:pl-3.5 pointer-coarse:text-body",
            current
              ? "bg-[rgb(111_157_255/0.2)] text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.55),inset_0_1px_0_rgb(255_255_255/0.14)]"
              : "bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:bg-fill-2 hover-fine:text-text data-[popup-open]:bg-fill-2 data-[popup-open]:text-text",
          )}
        >
          {current?.icon ?? icon}
          <span className="truncate">{current?.label ?? label}</span>
          <IconChevron size={12} className="shrink-0 rotate-90 opacity-60" />
        </button>
      }
    >
      <Command label={label} loop>
        {searchable && (
          <Command.Input
            autoFocus
            placeholder={`${label} …`}
            className="h-11 w-full border-b border-line bg-transparent px-3.5 text-[14.5px] text-text outline-none placeholder:text-text-3"
          />
        )}
        <Command.List className="max-h-[min(320px,50vh)] overflow-y-auto p-1.5">
          <Command.Empty className="px-3 py-5 text-center text-meta text-text-2">
            Nichts gefunden.
          </Command.Empty>
          <Item
            id=""
            label={allLabel}
            selected={!current}
            onSelect={() => choose(undefined)}
          />
          {groups.map((group) => (
            <Command.Group
              key={group ?? "none"}
              heading={group}
              className={listHeading}
            >
              {options
                .filter((option) => option.group === group)
                .map((option) => (
                  <Item
                    key={option.value}
                    id={option.value}
                    label={option.label}
                    icon={option.icon}
                    hint={option.hint}
                    selected={option.value === value}
                    onSelect={() => choose(option.value)}
                  />
                ))}
            </Command.Group>
          ))}
        </Command.List>
      </Command>
    </Popover>
  );
}

function Item({
  id,
  label,
  icon,
  hint,
  selected,
  onSelect,
}: {
  id: string;
  label: string;
  icon?: ReactNode;
  hint?: string;
  selected: boolean;
  onSelect: () => void;
}) {
  return (
    <Command.Item
      value={`${id} ${label}`}
      onSelect={onSelect}
      className={listItem}
    >
      {icon && (
        <span className="flex w-5 shrink-0 items-center justify-center">
          {icon}
        </span>
      )}
      <span className="flex-1 truncate">{label}</span>
      {hint && <span className="shrink-0 text-[12px] text-text-3">{hint}</span>}
      {selected && <IconCheck size={14} className="shrink-0 text-strom" />}
    </Command.Item>
  );
}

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

/**
 * One quiet row of filters: person, project or tier, weight, priority,
 * status (also done) and tag. Every value lives in the URL.
 */
export function FilterBar({
  search,
  onChange,
  showStatus,
}: {
  search: AlleSearch;
  onChange: (patch: Partial<AlleSearch>) => void;
  showStatus: boolean;
}) {
  const actors = useActors();
  const me = useMe();
  const projects = useProjects();
  const open = useQuery(opQuery("task.list", { limit: 500 })).data;
  const tags = useMemo(() => {
    const all = new Set(open?.flatMap((task) => task.tags) ?? []);
    if (search.tag) all.add(search.tag);
    return [...all].sort((a, b) => a.localeCompare(b, "de"));
  }, [open, search.tag]);

  const people: Option[] = [
    ...actors.humans.map((actor) => ({
      value: actor.handle,
      label: actor.handle === me.handle ? `${actor.name} (ich)` : actor.name,
      group: "Menschen",
      icon: <Avatar actor={actor} size="xs" />,
    })),
    ...actors.agents.map((actor) => ({
      value: actor.handle,
      label: actor.handle,
      group: "Agents",
      icon: <Avatar actor={actor} size="xs" />,
    })),
    { value: NOBODY, label: "Niemand", group: "Sonst" },
  ];
  const places: Option[] = tiers.flatMap((tier) => [
    {
      value: `ebene:${tier}`,
      label: `Alle in ${tierLabel[tier]}`,
      group: tierLabel[tier],
    },
    ...projects.tree(tier).flatMap((project) => [
      { value: project.slug, label: project.name, group: tierLabel[tier] },
      ...project.children.map((child) => ({
        value: child.slug,
        label: `${project.name} › ${child.name}`,
        group: tierLabel[tier],
      })),
    ]),
  ]);
  const active = Object.keys(search).length > 0;

  return (
    <div className="no-scrollbar -mx-[22px] flex items-center gap-2 overflow-x-auto px-[22px] py-1 sm:mx-0 sm:flex-wrap sm:overflow-visible sm:px-0">
      <FilterChip
        label="Person"
        value={search.wer}
        options={people}
        searchable
        onChange={(wer) => onChange({ wer })}
      />
      <FilterChip
        label="Projekt"
        value={
          search.projekt ?? (search.ebene ? `ebene:${search.ebene}` : undefined)
        }
        options={places}
        searchable
        onChange={(value) =>
          value?.startsWith("ebene:")
            ? onChange({
                ebene: value.slice(6) as AlleSearch["ebene"],
                projekt: undefined,
              })
            : onChange({ projekt: value, ebene: undefined })
        }
      />
      <FilterChip
        label="Gewicht"
        value={search.gewicht}
        options={(["big", "hard", "easy"] as Weight[]).map((weight) => ({
          value: weight,
          label: weightLabel[weight],
          hint: weightHint[weight],
        }))}
        onChange={(gewicht) => onChange({ gewicht: gewicht as Weight })}
      />
      <FilterChip
        label="Prio"
        value={search.prio}
        options={(["high", "mid", "low"] as Priority[]).map((priority) => ({
          value: priority,
          label: priorityLabel[priority],
        }))}
        onChange={(prio) => onChange({ prio: prio as Priority })}
      />
      {showStatus && (
        <FilterChip
          label="Status"
          allLabel="Alle offenen"
          value={search.status}
          options={statusOptions.map((status) => ({
            value: status,
            label: status === "alle" ? "Auch erledigte" : statusLabel[status],
          }))}
          onChange={(status) => onChange({ status: status as StatusFilter })}
        />
      )}
      {tags.length > 0 && (
        <FilterChip
          label="Tag"
          value={search.tag}
          options={tags.map((tag) => ({ value: tag, label: `#${tag}` }))}
          searchable={tags.length > 8}
          onChange={(tag) => onChange({ tag })}
        />
      )}
      {active && (
        <button
          type="button"
          onClick={() =>
            onChange({
              wer: undefined,
              projekt: undefined,
              ebene: undefined,
              gewicht: undefined,
              prio: undefined,
              status: undefined,
              tag: undefined,
            })
          }
          className="h-8 shrink-0 rounded-full px-2.5 text-meta font-medium text-text-2 outline-none transition-colors duration-150 hover-fine:text-text focus-visible:outline-solid max-sm:h-11 max-sm:px-3.5 pointer-coarse:h-11"
        >
          Zurücksetzen
        </button>
      )}
    </div>
  );
}
