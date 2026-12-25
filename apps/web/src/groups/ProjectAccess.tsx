import { useQuery } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { useState } from "react";
import { useT } from "../i18n";
import { errorText, opQuery } from "../lib/api";
import { useMe, useProjects } from "../shell/data";
import type { Project } from "../tasks/model";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import {
  groupsQuery,
  isAlone,
  levelKey,
  levelOf,
  type Overview,
  projectRows,
  ruleText,
} from "./model";
import {
  Follows,
  LevelMenu,
  useGroupName,
  useSetLevel,
  Visibility,
} from "./parts";

type Explained = OpOutput<"access.explain">;
type Place = Pick<Project, "slug" | "name" | "parentId">;

const few = 6;

/**
 * Who has one project and why, with the levels of its groups to choose. For
 * the workspace owner and an Admin of the project, who sees no other part of
 * the groups.
 */
export function ProjectAccess({ project }: { project: Place }) {
  const t = useT();
  const me = useMe();
  const owner = me.kind === "human" && me.role === "owner";
  const { byId } = useProjects();
  const { data, error } = useQuery(
    opQuery("access.explain", { project: project.slug }),
  );
  const groups = useQuery({ ...groupsQuery, enabled: owner });
  const failed = error ?? groups.error;
  // What is on screen stays there when only a later refresh fails.
  if (failed && !(data && (groups.data || !owner)))
    return (
      <p role="alert" className="px-6 pt-2 pb-6 text-body">
        {errorText(failed)}
      </p>
    );
  if (!data || (owner && !groups.data)) return <div className="h-60" />;
  const parent = project.parentId ? byId.get(project.parentId) : undefined;
  return (
    <AccessLists
      project={project.slug}
      explained={data}
      overview={
        groups.data ??
        overviewOf(
          data,
          project,
          project.parentId
            ? {
                // No address can be this: the project above is out of sight.
                slug: parent?.slug ?? "?",
                name: parent?.name ?? t("groups.theParent"),
              }
            : undefined,
        )
      }
      // Whoever sees only this project cannot be told what the other one has.
      parentUnknown={!owner}
    />
  );
}

/** The part of the groups that an Admin of one project may know. */
export function overviewOf(
  data: Explained,
  project: Pick<Place, "slug" | "name">,
  above?: { slug: string; name: string },
): Overview {
  // An archived parent is in no list, but its settings still count here.
  const parent =
    data.closedBy && data.closedBy.slug !== project.slug
      ? data.closedBy
      : above;
  const everyone = data.everyone !== "none";
  const shared = everyone || data.groups.length > 0;
  // Settings that come from a parent out of sight have no name (`closedBy`).
  const rule = data.closedBy?.slug ?? (shared ? parent?.slug : undefined);
  const group = (name: string, level: Explained["everyone"]) => ({
    // The operations take a name too, and an Admin is not told the ids.
    id: name,
    name,
    builtIn: false,
    members: data.people.flatMap((person) =>
      person.kind === "human" && person.groups.includes(name)
        ? [person.handle]
        : [],
    ),
    projects:
      rule !== undefined && level !== "none" ? [{ slug: rule, level }] : [],
  });
  return {
    enforced: true,
    people: data.people.flatMap(({ kind, handle, name, why }) =>
      kind === "human"
        ? [{ handle, name, owner: why === "owner", disabled: false }]
        : [],
    ),
    groups: [
      {
        ...group("Everyone", data.everyone),
        builtIn: true,
        members: data.people.flatMap(({ kind, handle }) =>
          kind === "human" ? [handle] : [],
        ),
        // Its row says that the settings are here, though all may be None.
        projects:
          rule !== undefined ? [{ slug: rule, level: data.everyone }] : [],
      },
      ...data.groups.map(({ name, level }) => group(name, level)),
      ...data.otherGroups.map((name) => group(name, "none")),
    ],
    projects: [
      ...(parent ? [{ ...parent, parent: null, archived: false }] : []),
      {
        slug: project.slug,
        name: project.name,
        parent: parent?.slug ?? null,
        archived: false,
      },
    ],
  };
}

export function AccessLists({
  project,
  explained,
  overview,
  parentUnknown = false,
}: {
  project: string;
  explained: Explained;
  overview: Overview;
  parentUnknown?: boolean;
}) {
  const t = useT();
  const groupName = useGroupName();
  const { set, question } = useSetLevel(overview, parentUnknown);
  const [all, setAll] = useState(false);
  // A group stays in place when its level becomes None.
  const [first] = useState(
    () =>
      new Set(
        explained.groups
          .filter(({ level }) => level !== "none")
          .map(({ name }) => name),
      ),
  );
  const row = projectRows(overview).find(({ slug }) => slug === project);
  if (!row) return null;
  const order = [...overview.groups].sort(
    (a, b) =>
      Number(b.builtIn) - Number(a.builtIn) ||
      Number(first.has(b.name)) - Number(first.has(a.name)),
  );
  const shown = order.filter(
    (group) =>
      all ||
      order.length <= few ||
      group.builtIn ||
      first.has(group.name) ||
      levelOf(group, row) !== "none",
  );
  const why = (person: Explained["people"][number]) =>
    person.level === "none"
      ? null
      : person.why === "owner"
        ? t("groups.whyOwner")
        : person.why === "groups"
          ? t("groups.whyThrough", { groups: person.groups.join(", ") })
          : person.why === "open"
            ? t("groups.whyThrough", { groups: t("groups.everyone") })
            : t("groups.whyAgent");
  return (
    <div className="flex flex-col gap-6 px-6 pt-1 pb-6">
      <div>
        {isAlone(overview) ? (
          <p className="text-meta text-pretty text-text-2">
            {t(ruleText.alone)}
          </p>
        ) : null}
        <Visibility row={row} overview={overview} />
        <Follows row={row} overview={overview} />
      </div>
      <section aria-labelledby="access-groups">
        <h3 id="access-groups" className="text-title font-semibold text-text">
          {t("groups.title")}
        </h3>
        <p className="mt-0.5 mb-1 text-meta text-pretty text-text-2">
          {t("groups.levelsHint")}
        </p>
        <ul className="divide-y divide-line">
          {shown.map((group) => (
            <li
              key={group.id}
              className="flex min-h-12 items-center justify-between gap-4 py-1"
            >
              <span className="min-w-0 truncate text-body font-medium text-text">
                {groupName(group)}
              </span>
              <LevelMenu
                group={group}
                row={row}
                overview={overview}
                disabled={!overview.enforced}
                mayOpen={!parentUnknown}
                onChange={(level) => set(group, [row], level)}
              />
            </li>
          ))}
        </ul>
        {shown.length < order.length && (
          <Button
            variant="ghost"
            size="sm"
            className="mt-2 -ml-3"
            onClick={() => setAll(true)}
          >
            {t("groups.showAllGroups", { count: order.length - 1 })}
          </Button>
        )}
      </section>
      <section aria-labelledby="access-people">
        <h3 id="access-people" className="text-title font-semibold text-text">
          {t("groups.people")}
        </h3>
        <ul className="divide-y divide-line">
          {explained.people.map((person) => (
            <li
              key={person.handle}
              className="flex min-h-12 items-center justify-between gap-4 py-1.5"
            >
              <span className="min-w-0">
                <span className="block truncate text-body font-medium text-text">
                  {person.name}
                </span>
                {why(person) && (
                  <span className="block truncate text-meta text-text-2">
                    {why(person)}
                  </span>
                )}
              </span>
              <span
                className={cx(
                  "shrink-0 text-meta",
                  person.level === "none" ? "text-text-3" : "text-text",
                )}
              >
                {t(
                  person.level === "none"
                    ? "groups.hidden"
                    : levelKey[person.level],
                )}
              </span>
            </li>
          ))}
        </ul>
      </section>
      {question}
    </div>
  );
}
