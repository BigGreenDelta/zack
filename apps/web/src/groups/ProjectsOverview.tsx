import { useState } from "react";
import { useT } from "../i18n";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconChevron } from "../ui/icons";
import {
  type Group,
  hiddenFrom,
  levelOf,
  matches,
  type Overview,
  type ProjectRow,
  projectRows,
  ruleText,
} from "./model";
import { solidSheet } from "./panes";
import { LevelMenu, SearchField, useSetLevel, Visibility } from "./parts";

/** Every project with every group: who may do what, and what is hidden. */
export function ProjectsOverview({
  overview,
  explain,
  ask,
}: {
  overview: Overview;
  explain: (project: string) => void;
  /** Shows what one person sees. */
  ask: (person: string) => void;
}) {
  const t = useT();
  const { set } = useSetLevel();
  const [query, setQuery] = useState("");
  const [onlyHidden, setOnlyHidden] = useState(false);
  const rows = projectRows(overview);
  const names = new Map(
    overview.projects.map(({ slug, name }) => [slug, name]),
  );
  const typed = query.trim();
  // A person finds the projects hidden from them, and the way to all they see.
  const people = typed
    ? overview.people.filter(
        (person) =>
          !person.disabled && matches(typed, person.name, person.handle),
      )
    : [];
  const shown = rows.filter(
    (row) =>
      (!onlyHidden || row.rule) &&
      (!typed ||
        matches(typed, row.name) ||
        hiddenFrom(row, overview).some((person) => people.includes(person))),
  );
  const hidden = rows.filter((row) => row.rule).length;
  if (!rows.length)
    return <p className="text-body text-text-2">{t("groups.noProjects")}</p>;
  const name = (row: ProjectRow) => (
    <button
      type="button"
      onClick={() => explain(row.slug)}
      title={t("groups.explainTitle", { project: row.name })}
      style={{ paddingLeft: typed || onlyHidden ? 0 : row.depth * 18 }}
      className="group/name flex min-h-13 w-full min-w-0 flex-col justify-center rounded-[8px] py-1.5 text-left outline-none focus-visible:outline-solid"
    >
      <span className="max-w-full truncate text-body font-medium text-text group-hover/name:underline">
        {row.name}
      </span>
      <Visibility row={row} overview={overview} />
      {row.rule && row.rule !== row.slug ? (
        <span className="max-w-full truncate text-meta text-text-2">
          {t("groups.asParent", { project: names.get(row.rule) ?? row.rule })}
        </span>
      ) : row.archived ? (
        <span className="text-meta text-text-2">{t("groups.archivedRow")}</span>
      ) : null}
    </button>
  );
  const cell = (group: Group, row: ProjectRow, withGroup = false) => (
    <LevelMenu
      group={group}
      row={row}
      withGroup={withGroup}
      disabled={!overview.enforced}
      onChange={(level) => set(group, [row], level)}
    />
  );
  return (
    <div className="flex min-w-0 flex-col gap-3">
      <p className="max-w-[72ch] text-meta text-pretty text-text-2">
        {t(ruleText.projects)}
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <SearchField
          label={t("groups.findEither")}
          value={query}
          onChange={setQuery}
          className="flex-1 basis-60"
        />
        <button
          type="button"
          aria-pressed={onlyHidden}
          onClick={() => setOnlyHidden((now) => !now)}
          className={cx(
            "press h-10 shrink-0 rounded-full px-3.5 text-meta font-medium outline-none focus-visible:outline-solid pointer-coarse:h-12",
            onlyHidden ? "tone-strom text-text" : "glass-chip text-text-2",
          )}
        >
          {t("groups.onlyHidden", { count: hidden })}
        </button>
      </div>
      {people.length > 0 && people.length <= 5 && (
        <div className="flex flex-wrap gap-1.5">
          {people.map((person) => (
            <Button
              key={person.handle}
              size="sm"
              onClick={() => ask(person.handle)}
            >
              {t("groups.askWho", { name: person.name })}
              <IconChevron size={13} />
            </Button>
          ))}
        </div>
      )}
      <p role="status" className="text-meta text-text-2 empty:hidden">
        {shown.length
          ? null
          : t(typed ? "webTasks.nothingFound" : "groups.nothingHidden")}
      </p>
      {shown.length > 0 && (
        <>
          {/* Narrow: the groups as chips under each project. */}
          <ul className="glass-tile divide-y divide-line rounded-[18px] px-4 py-1 @2xl:hidden">
            {shown.map((row) => (
              <li key={row.slug} className="py-2">
                {name(row)}
                <div className="flex flex-wrap gap-1.5 pt-1 pb-1.5">
                  {overview.groups
                    // An open project has no levels yet; only a closed one
                    // says something about each group.
                    .filter((group) => row.rule || group === overview.groups[0])
                    .filter(
                      (group) =>
                        !row.rule ||
                        overview.groups.length < 4 ||
                        levelOf(group, row) !== "none",
                    )
                    .map((group) => (
                      <span key={group.id} className="max-w-full">
                        {cell(group, row, true)}
                      </span>
                    ))}
                </div>
              </li>
            ))}
          </ul>
          <section
            aria-label={t("groups.tabProjects")}
            // biome-ignore lint/a11y/noNoninteractiveTabindex: the keyboard scrolls it sideways
            tabIndex={0}
            className={cx(
              "hidden overflow-x-auto rounded-[18px] border border-line outline-none focus-visible:outline-solid @2xl:block",
              solidSheet,
            )}
          >
            <table className="w-full border-separate border-spacing-0 text-left text-meta">
              <thead>
                <tr>
                  <th
                    scope="col"
                    className={cx(
                      "sticky left-0 z-1 h-11 min-w-60 px-4 text-eyebrow font-semibold text-text-2",
                      solidSheet,
                    )}
                  >
                    {t("labels.fieldProject")}
                  </th>
                  {overview.groups.map((group) => (
                    <th
                      key={group.id}
                      scope="col"
                      className="h-11 min-w-24 px-3 text-eyebrow font-semibold text-text-2"
                    >
                      <span
                        className="block max-w-36 truncate"
                        title={group.name}
                      >
                        {group.name}
                      </span>
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {shown.map((row) => (
                  <tr key={row.slug}>
                    <th
                      scope="row"
                      className={cx(
                        "sticky left-0 z-1 max-w-80 border-t border-line px-4 font-normal",
                        solidSheet,
                      )}
                    >
                      {name(row)}
                    </th>
                    {overview.groups.map((group) => (
                      <td key={group.id} className="border-t border-line px-1">
                        {cell(group, row)}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
        </>
      )}
    </div>
  );
}
