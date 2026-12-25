import type { OpInput } from "@zack/core";
import { type RefObject, useRef, useState } from "react";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { Toggle } from "../settings/Toggle";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { FieldMessage } from "../ui/Input";
import { IconPencil, IconTrash } from "../ui/icons";
import {
  type Choice,
  candidates,
  countLevels,
  type Group,
  levelKey,
  levelOf,
  levelsFor,
  matches,
  type Overview,
  projectRows,
  ruleText,
} from "./model";
import { solidSheet } from "./panes";
import {
  Follows,
  LevelMenu,
  SearchField,
  useChange,
  useGroupName,
  useSetLevel,
  Visibility,
} from "./parts";

/** What a group can do, in one line: "Edit in 3 projects, View in 5". */
export function useCan() {
  const t = useT();
  return (group: Group, overview: Overview) => {
    const { admin, edit, view } = countLevels(group, projectRows(overview));
    if (!admin && !edit && !view) return t("groups.canNothing");
    return [
      admin && t("groups.canAdmin", { count: admin }),
      edit && t("groups.canEdit", { count: edit }),
      view && t("groups.canView", { count: view }),
    ]
      .filter(Boolean)
      .join(", ");
  };
}

/** One group: who is in it, and what it may do in which project. */
export function GroupPane({
  group,
  overview,
  heading,
  rename,
  remove,
}: {
  group: Group;
  overview: Overview;
  heading: RefObject<HTMLHeadingElement | null>;
  rename: () => void;
  remove: () => void;
}) {
  const t = useT();
  const can = useCan();
  const groupName = useGroupName();
  return (
    <div className="flex min-w-0 flex-col gap-6">
      <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
        <div className="min-w-0 flex-1 basis-60">
          <h3
            ref={heading}
            tabIndex={-1}
            className="text-panel font-semibold break-words text-text outline-none"
          >
            {groupName(group)}
            {group.builtIn && <BuiltIn />}
          </h3>
          <p className="mt-0.5 text-body text-text">{can(group, overview)}</p>
        </div>
        {overview.enforced && !group.builtIn && (
          <div className="flex gap-1.5">
            <Button size="sm" icon={<IconPencil size={14} />} onClick={rename}>
              {t("groups.rename")}
            </Button>
            <Button size="sm" icon={<IconTrash size={14} />} onClick={remove}>
              {t("groups.delete")}
            </Button>
          </div>
        )}
      </div>
      <div className="grid min-w-0 gap-8 @4xl:grid-cols-[minmax(0,2fr)_minmax(0,3fr)] @4xl:gap-10">
        {group.builtIn ? (
          <AllPeople count={group.members.length} />
        ) : (
          <Members group={group} overview={overview} />
        )}
        <GroupProjects group={group} overview={overview} />
      </div>
    </div>
  );
}

/** The mark of Everyone: nobody can rename or delete it. */
export function BuiltIn() {
  const t = useT();
  return (
    <span className="ml-2 inline-block rounded-full border border-line px-2 py-0.5 align-middle text-eyebrow font-medium whitespace-nowrap text-text-2">
      {t("groups.builtIn")}
    </span>
  );
}

/** Who is in Everyone is no choice, so there is nothing to switch. */
function AllPeople({ count }: { count: number }) {
  const t = useT();
  return (
    <section aria-labelledby="everyone-members" className="min-w-0">
      <h4
        id="everyone-members"
        className="flex items-baseline gap-2 text-title font-semibold text-text"
      >
        {t("groups.members")}
        <span className="tabular text-meta font-normal text-text-2">
          {count}
        </span>
      </h4>
      <p className="mt-0.5 max-w-[60ch] text-body text-pretty text-text-2">
        {t(ruleText.everyone)}
      </p>
    </section>
  );
}

const some = 6;

function Members({ group, overview }: { group: Group; overview: Overview }) {
  const t = useT();
  const change = useChange((input: OpInput<"group.member">) =>
    op("group.member", input),
  );
  const [query, setQuery] = useState("");
  // Who was in when the group was chosen stays on top and in place: a switch
  // never moves away under the finger or the focus.
  const [first] = useState(() => new Set(group.members));
  const [seen, setSeen] = useState(first);
  const [all, setAll] = useState(false);
  const people = candidates(group, overview).sort(
    (a, b) => Number(first.has(b.handle)) - Number(first.has(a.handle)),
  );
  const few = people.length <= some;
  const shown = people.filter((person) =>
    query.trim()
      ? matches(query, person.name, person.handle)
      : few ||
        all ||
        seen.has(person.handle) ||
        group.members.includes(person.handle),
  );
  return (
    <section aria-labelledby={`members-${group.id}`} className="min-w-0">
      <h4
        id={`members-${group.id}`}
        className="flex items-baseline gap-2 text-title font-semibold text-text"
      >
        {t("groups.members")}
        <span className="tabular text-meta font-normal text-text-2">
          {group.members.length}
        </span>
      </h4>
      <p className="mt-0.5 mb-2.5 text-meta text-text-2">
        {t("groups.membersHint")}
      </p>
      {!few && (
        <SearchField
          label={t("groups.findPerson")}
          value={query}
          onChange={setQuery}
          className="mb-1.5"
        />
      )}
      <div className="divide-y divide-line">
        {shown.map((person) => (
          <Toggle
            key={person.handle}
            label={person.name}
            hint={
              person.disabled
                ? t("groups.disabledHint")
                : person.owner
                  ? t("groups.ownerHint")
                  : `@${person.handle}`
            }
            checked={group.members.includes(person.handle)}
            disabled={!overview.enforced}
            busy={change.isPending}
            onChange={(member) => {
              setSeen((now) => new Set(now).add(person.handle));
              change.mutate({
                group: group.id,
                person: person.handle,
                member,
              });
            }}
          />
        ))}
      </div>
      <Rest
        shown={shown.length}
        total={people.length}
        searching={!!query.trim()}
        empty={t("groups.nobody")}
        more={t("groups.allPeople", { count: people.length })}
        onAll={() => setAll(true)}
      />
      <FieldMessage>
        {change.error ? errorText(change.error) : null}
      </FieldMessage>
    </section>
  );
}

function GroupProjects({
  group,
  overview,
}: {
  group: Group;
  overview: Overview;
}) {
  const t = useT();
  const { set, busy, question } = useSetLevel(overview);
  const rows = projectRows(overview);
  const [query, setQuery] = useState("");
  const [seen, setSeen] = useState(
    () =>
      new Set(
        rows
          .filter((row) => levelOf(group, row) !== "none")
          .map(({ slug }) => slug),
      ),
  );
  const [all, setAll] = useState(false);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const title = useRef<HTMLHeadingElement>(null);
  const few = rows.length <= some || !seen.size;
  const shown = rows.filter((row) =>
    query.trim()
      ? matches(query, row.name)
      : few || all || seen.has(row.slug) || levelOf(group, row) !== "none",
  );
  // What a search hides stays chosen, and is counted.
  const picked = rows.filter(({ slug }) => chosen.has(slug));
  const allPicked =
    shown.length > 0 && shown.every(({ slug }) => chosen.has(slug));
  const pick = (slugs: string[], on: boolean) =>
    setChosen((now) => {
      const next = new Set(now);
      for (const slug of slugs)
        if (on) next.add(slug);
        else next.delete(slug);
      return next;
    });
  const keep = (slugs: string[]) =>
    setSeen((now) => new Set([...now, ...slugs]));
  const setPicked = (level: Choice) => {
    keep(picked.map(({ slug }) => slug));
    set(group, picked, level, () => {
      setChosen(new Set());
      // The pressed button goes away with the choice.
      title.current?.focus({ preventScroll: true });
    });
  };
  return (
    <section aria-labelledby={`projects-${group.id}`} className="min-w-0">
      <h4
        id={`projects-${group.id}`}
        ref={title}
        tabIndex={-1}
        className="text-title font-semibold text-text outline-none"
      >
        {t("nav.projects")}
      </h4>
      <p className="mt-0.5 mb-2.5 text-meta text-text-2">
        {t(ruleText.perProject)}
      </p>
      {rows.length > some && (
        <SearchField
          label={t("groups.findProject")}
          value={query}
          onChange={setQuery}
          className="mb-1.5"
        />
      )}
      {overview.enforced && shown.length > 0 && (
        <div
          className={cx(
            "-mx-2 flex min-h-12 flex-wrap items-center gap-x-3 gap-y-1.5 rounded-control px-2 py-1.5",
            picked.length > 0 && ["sticky top-0 z-1", solidSheet].join(" "),
          )}
        >
          <label className="flex min-h-9 cursor-pointer items-center gap-2.5 text-meta text-text-2">
            <input
              type="checkbox"
              checked={allPicked}
              ref={(box) => {
                if (box) box.indeterminate = !allPicked && picked.length > 0;
              }}
              onChange={() =>
                pick(
                  shown.map(({ slug }) => slug),
                  !allPicked,
                )
              }
              className="size-4 accent-[var(--color-strom)]"
            />
            {picked.length
              ? t("groups.chosen", { count: picked.length })
              : t("groups.chooseAll")}
          </label>
          {picked.length > 0 && (
            <fieldset
              aria-label={t("groups.setChosen")}
              className="m-0 flex flex-wrap gap-1.5 border-0 p-0"
            >
              {levelsFor(group).map((level) => (
                <Button
                  key={level}
                  size="sm"
                  disabled={busy}
                  onClick={() => setPicked(level)}
                >
                  {t(levelKey[level])}
                </Button>
              ))}
              {picked.every(({ parent }) => parent) && (
                <Button
                  size="sm"
                  disabled={busy}
                  onClick={() => setPicked("parent")}
                >
                  {t("groups.asParents", { count: picked.length })}
                </Button>
              )}
            </fieldset>
          )}
        </div>
      )}
      <ul className="divide-y divide-line">
        {shown.map((row) => (
          <li
            key={row.slug}
            className="flex min-h-14 items-center gap-2 py-1"
            style={{ paddingLeft: query.trim() ? 0 : row.depth * 18 }}
          >
            <label
              className={cx(
                "flex min-h-12 min-w-0 flex-1 items-center gap-2.5",
                overview.enforced && "cursor-pointer",
              )}
            >
              <input
                type="checkbox"
                disabled={!overview.enforced}
                checked={chosen.has(row.slug)}
                onChange={(event) => pick([row.slug], event.target.checked)}
                className="size-4 shrink-0 accent-[var(--color-strom)]"
              />
              <span className="min-w-0">
                <span className="block truncate text-body font-medium text-text">
                  {row.name}
                </span>
                <Visibility row={row} overview={overview} />
                <Follows row={row} overview={overview} />
              </span>
            </label>
            <LevelMenu
              group={group}
              row={row}
              overview={overview}
              // Not while a change runs: a disabled button cannot take the
              // focus back when the question before opening a project closes.
              disabled={!overview.enforced}
              onChange={(level) => {
                keep([row.slug]);
                set(group, [row], level);
              }}
            />
          </li>
        ))}
      </ul>
      <Rest
        shown={shown.length}
        total={rows.length}
        searching={!!query.trim()}
        empty={t("groups.noProjects")}
        more={t("groups.allProjects", { count: rows.length })}
        onAll={() => setAll(true)}
      />
      {question}
    </section>
  );
}

/** Below a list that shows only the group's own: the way to the rest. */
function Rest({
  shown,
  total,
  searching,
  empty,
  more,
  onAll,
}: {
  shown: number;
  total: number;
  searching: boolean;
  empty: string;
  more: string;
  onAll: () => void;
}) {
  const t = useT();
  return (
    <>
      <p role="status" className="text-meta text-text-2">
        {shown ? null : searching ? t("webTasks.nothingFound") : empty}
      </p>
      {!searching && shown < total && (
        <Button
          variant="ghost"
          size="sm"
          className="mt-2 -ml-3"
          onClick={onAll}
        >
          {more}
        </Button>
      )}
    </>
  );
}
