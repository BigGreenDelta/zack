import { useQuery } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { useState } from "react";
import { useT } from "../i18n";
import { errorText, opQuery } from "../lib/api";
import { useActors } from "../shell/data";
import { cx } from "../ui/cx";
import { IconEye, IconLock } from "./icons";
import {
  levelKey,
  levelOf,
  matches,
  type Overview,
  projectRows,
} from "./model";
import { BackToList, ListButton, twoPanes } from "./panes";
import { SearchField, Sign, useGroupName } from "./parts";

type Sees = OpOutput<"access.sees">;

/** "What does Lea see?", for a person or an agent. */
export function WhoSees({
  overview,
  who,
  choose,
}: {
  overview: Overview;
  who?: string;
  choose: (who?: string) => void;
}) {
  const t = useT();
  const actors = useActors();
  const [query, setQuery] = useState("");
  const list = [...actors.humans, ...actors.agents].filter(
    (actor) => !actor.disabledAt,
  );
  const shown = list.filter(
    (actor) => !query.trim() || matches(query, actor.name, actor.handle),
  );
  const current = who ?? list[0]?.handle;
  const part = (title: string, kind: "human" | "agent") => {
    const items = shown.filter((actor) => actor.kind === kind);
    return items.length ? (
      <div>
        <h3 className="px-3 pt-2 pb-1 text-eyebrow font-semibold text-text-2">
          {title}
        </h3>
        <ul className="flex flex-col gap-0.5">
          {items.map((actor) => (
            <li key={actor.handle}>
              <ListButton
                current={actor.handle === current}
                onClick={() => choose(actor.handle)}
                title={actor.name}
                detail={`@${actor.handle}`}
              />
            </li>
          ))}
        </ul>
      </div>
    ) : null;
  };
  return (
    <div className={twoPanes}>
      <div className={cx("min-w-0", who && "@max-2xl:hidden")}>
        <SearchField
          label={t("groups.findActor")}
          value={query}
          onChange={setQuery}
          className="mb-1"
        />
        {part(t("groups.people"), "human")}
        {part(t("nav.agents"), "agent")}
        <p role="status" className="px-3 text-meta text-text-2">
          {shown.length ? null : t("webTasks.nothingFound")}
        </p>
      </div>
      <div className={cx("min-w-0", !who && "@max-2xl:hidden")}>
        <BackToList onClick={() => choose(undefined)}>
          {t("groups.allWho")}
        </BackToList>
        {current && <Answer key={current} who={current} overview={overview} />}
      </div>
    </div>
  );
}

function Answer({ who, overview }: { who: string; overview: Overview }) {
  const t = useT();
  const { data, error } = useQuery(opQuery("access.sees", { actor: who }));
  const [query, setQuery] = useState("");
  if (error)
    return (
      <p role="alert" className="text-body text-text-2">
        {errorText(error)}
      </p>
    );
  if (!data) return <div className="h-60" />;
  const order = new Map(
    projectRows({
      ...overview,
      // An archived project is listed only while a group has it.
      projects: data.projects,
    }).map((row, index) => [row.slug, { ...row, index }]),
  );
  const rows = data.projects
    .filter(({ slug }) => order.has(slug))
    .sort(
      (a, b) =>
        (order.get(a.slug)?.index ?? 0) - (order.get(b.slug)?.index ?? 0),
    );
  const { name } = data.actor;
  const found = rows.filter((row) => !query.trim() || matches(query, row.name));
  const sees = rows.filter(({ level }) => level !== "none");
  const parts = [
    { title: t("groups.sees"), rows: found.filter((r) => r.level !== "none") },
    {
      title: t("groups.seesNot"),
      rows: found.filter((r) => r.level === "none"),
    },
  ];
  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div>
        <h3 className="text-panel font-semibold break-words text-text">
          {t("groups.whatSees", { name })}
        </h3>
        <p className="mt-0.5 text-body text-text">
          {sees.length === rows.length
            ? t("groups.seesAll", { count: rows.length })
            : t("groups.seesSome", { count: sees.length, total: rows.length })}
        </p>
        {data.person && (
          <p className="mt-0.5 text-meta text-text-2">
            {t(data.own ? "groups.agentOwn" : "groups.agentAs", {
              person: data.person,
            })}
          </p>
        )}
      </div>
      {rows.length > 6 && (
        <SearchField
          label={t("groups.findProject")}
          value={query}
          onChange={setQuery}
        />
      )}
      {parts.map(
        (part) =>
          part.rows.length > 0 && (
            <section key={part.title}>
              <h4 className="flex items-baseline gap-2 pb-1 text-title font-semibold text-text">
                {part.title}
                <span className="tabular text-meta font-normal text-text-2">
                  {part.rows.length}
                </span>
              </h4>
              <ul className="divide-y divide-line">
                {part.rows.map((row) => (
                  <li
                    key={row.slug}
                    className="flex min-h-13 items-center justify-between gap-4 py-1.5"
                  >
                    <span className="min-w-0">
                      <span className="block truncate text-body font-medium text-text">
                        {row.name}
                      </span>
                      <Why row={row} data={data} overview={overview} />
                    </span>
                    <span className="shrink-0 text-meta font-medium text-text">
                      {t(
                        row.level === "none"
                          ? "groups.hidden"
                          : levelKey[row.level],
                      )}
                    </span>
                  </li>
                ))}
              </ul>
            </section>
          ),
      )}
      <p role="status" className="text-meta text-text-2">
        {found.length ? null : t("webTasks.nothingFound")}
      </p>
    </div>
  );
}

function Why({
  row,
  data,
  overview,
}: {
  row: Sees["projects"][number];
  data: Sees;
  overview: Overview;
}) {
  const t = useT();
  const groupName = useGroupName();
  const through = row.groups.join(", ");
  if (row.level === "none") {
    // Its person may see it; the choice for this agent leaves it out.
    const left = data.own && (row.why !== "groups" || through);
    const at = projectRows(overview).find(({ slug }) => slug === row.slug);
    const owners = overview.groups
      .filter((group) => at && levelOf(group, at) !== "none")
      .map(groupName)
      .join(", ");
    return (
      <Sign icon={<IconLock />}>
        {left
          ? t("groups.whyNotChosen")
          : owners
            ? t("groups.whyOnly", { groups: owners })
            : t("groups.unshared")}
      </Sign>
    );
  }
  return (
    <Sign icon={row.why === "open" ? <IconEye /> : <IconLock />} quiet>
      {row.why === "open"
        ? t("groups.whyThrough", { groups: t("groups.everyone") })
        : row.why === "owner"
          ? t("groups.whyOwner")
          : t("groups.whyThrough", { groups: through })}
    </Sign>
  );
}
