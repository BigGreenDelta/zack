import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { useAi, useMe, useProjects } from "../shell/data";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { FieldMessage } from "../ui/Input";
import { IconArrowUp, IconMore, IconPlus } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { ChoreAccess, ChoreRequest } from "./ChoreAccess";
import { ChoreActivity } from "./ChoreActivity";
import { ChoreScope } from "./ChoreScope";
import { type Choice, groupPicks, liveChores, movePick } from "./chores";

export function ChoreSettings() {
  const t = useT();
  const owner = useMe().role === "owner";
  const key = useAi();
  const projects = useProjects();
  const client = useQueryClient();
  const { data, error } = useQuery({ ...liveChores, enabled: owner });
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<string>();
  const [menu, setMenu] = useState<string>();
  const [drag, setDrag] = useState<string>();
  const [target, setTarget] = useState<string>();
  const save = useMutation({
    mutationFn: (choices: Choice[]) =>
      op("ai.chore_picks", {
        picks: choices.map(({ agent, project }) => ({ agent, project })),
      }),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: liveChores.queryKey });
      setEditing(undefined);
      setAdding(false);
    },
  });
  if (!owner) return null;
  if (!data)
    return error ? <FieldMessage>{errorText(error)}</FieldMessage> : null;
  const { agents, picks, requests } = data;
  const groups = groupPicks(picks);
  const available = agents.filter(
    (a) => !groups.some((g) => g.agent === a.agent),
  );
  const busy = save.isPending;
  const move = (from: number, to: number) => {
    if (!busy && from !== to && from >= 0)
      save.mutate(movePick(groups, from, to).flatMap((g) => g.rows));
  };
  const change = (agent: string, choices: Choice[]) => {
    const next = groups.flatMap<Choice>((g) =>
      g.agent === agent ? choices : g.rows,
    );
    if (!groups.some((g) => g.agent === agent)) next.push(...choices);
    save.mutate(next);
  };
  const scope = (agent: string, rows: Choice[]) => (
    <ChoreScope
      key={agent}
      agent={agent}
      rows={rows}
      busy={busy}
      onCancel={() => setEditing(undefined)}
      onSave={(choices) => change(agent, choices)}
    />
  );
  return (
    <>
      <section className="glass-tile flex flex-col gap-2 rounded-[18px] px-4 py-3 text-meta text-text-2 [overflow-wrap:anywhere]">
        <h3 className="text-body font-semibold text-text">
          {t("webAgents.choreTitle")}
        </h3>
        <p>{t("webAgents.choreOrder")}</p>
        {!groups.length && <p className="py-1">{t("webAgents.choreNone")}</p>}
        <ol className="divide-y divide-line">
          {groups.map(({ agent, rows }, i) => {
            const who = agents.find((a) => a.agent === agent);
            const label = rows
              .map((p) =>
                p.project
                  ? (projects.bySlug.get(p.project)?.name ?? p.project)
                  : t("webAgents.choreEverything"),
              )
              .join(", ");
            const locked = busy || !!editing;
            return (
              <li
                key={agent}
                className={cx(
                  "flex flex-col gap-1.5 py-2",
                  target === agent && drag !== agent && "bg-fill-2",
                )}
                onDragOver={(event) => {
                  if (drag && !locked) {
                    event.preventDefault();
                    setTarget(agent);
                  }
                }}
                onDrop={(event) => {
                  if (drag && !locked) {
                    event.preventDefault();
                    move(
                      groups.findIndex((g) => g.agent === drag),
                      i,
                    );
                  }
                }}
              >
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    disabled={locked}
                    aria-label={t("webAgents.moreFor", { handle: agent })}
                    onClick={() => setMenu(agent)}
                    draggable={!locked}
                    onDragStart={(event) => {
                      event.dataTransfer.effectAllowed = "move";
                      event.dataTransfer.setData("text/plain", agent);
                      setDrag(agent);
                    }}
                    onDragEnd={() => {
                      setDrag(undefined);
                      setTarget(undefined);
                    }}
                    className="tabular flex size-8 shrink-0 cursor-grab items-center justify-center rounded-control bg-fill-2 font-medium text-text active:cursor-grabbing"
                  >
                    {i + 1}
                  </button>
                  <div className="min-w-0 flex-1">
                    <p className="flex flex-wrap items-baseline gap-x-2">
                      <span className="font-mono font-medium text-text">
                        @{agent}
                      </span>
                      {who && (
                        <span
                          className={who.online ? "text-strom" : "text-text-2"}
                        >
                          {t(
                            who.online
                              ? "webAgents.choreOnline"
                              : Date.parse(who.pauseUntil ?? "") > Date.now()
                                ? "webAgents.chorePausedShort"
                                : "webAgents.choreOfflineShort",
                          )}
                        </span>
                      )}
                    </p>
                    <button
                      type="button"
                      className="block w-full text-left text-text-2 underline decoration-line-strong underline-offset-4 hover-fine:text-text disabled:no-underline"
                      disabled={locked || !who?.enabled}
                      onClick={() => setEditing(agent)}
                    >
                      {label}
                    </button>
                  </div>
                  <Menu
                    open={menu === agent}
                    onOpenChange={(open) => setMenu(open ? agent : undefined)}
                    label={t("webAgents.moreFor", { handle: agent })}
                    trigger={
                      <Button
                        square
                        variant="ghost"
                        disabled={locked}
                        icon={<IconMore />}
                      />
                    }
                    items={[
                      {
                        label: t("webAgents.choreChange"),
                        disabled: !who?.enabled,
                        onSelect: () => setEditing(agent),
                      },
                      {
                        label: t("fields.moveUp"),
                        icon: <IconArrowUp />,
                        disabled: i === 0,
                        onSelect: () => move(i, i - 1),
                      },
                      {
                        label: t("fields.moveDown"),
                        icon: <IconArrowUp className="rotate-180" />,
                        disabled: i === groups.length - 1,
                        onSelect: () => move(i, i + 1),
                      },
                      "separator",
                      {
                        label: t("webAgents.choreRemove"),
                        tone: "danger",
                        onSelect: () => change(agent, []),
                      },
                    ]}
                  />
                </div>
                {editing === agent && scope(agent, rows)}
                <ChoreAccess who={who} rows={rows} requests={requests} />
              </li>
            );
          })}
        </ol>
        <Button
          size="sm"
          variant="secondary"
          icon={<IconPlus />}
          className="self-start"
          disabled={busy}
          aria-expanded={adding}
          onClick={() => {
            setAdding(!adding);
            setEditing(undefined);
          }}
        >
          {t("webAgents.choreAdd")}
        </Button>
        {adding && (
          <div className="well max-h-80 overflow-auto rounded-card px-3 py-2">
            {!available.length && <p>{t("webAgents.choreAllAdded")}</p>}
            {available.map((a) => (
              <div key={a.id} className="py-1">
                <div className="flex min-h-11 flex-wrap items-center justify-between gap-2">
                  <span>
                    <span className="font-mono text-text">@{a.agent}</span> · @
                    {a.person}
                  </span>
                  {a.enabled ? (
                    <Button
                      size="sm"
                      disabled={busy}
                      onClick={() => setEditing(a.agent)}
                    >
                      {t("webAgents.choreAdd")}
                    </Button>
                  ) : (
                    <ChoreRequest
                      ask={{ agent: a.agent }}
                      requests={requests}
                    />
                  )}
                </div>
                {editing === a.agent && scope(a.agent, [])}
              </div>
            ))}
          </div>
        )}
        <FieldMessage>
          {save.isError ? errorText(save.error) : null}
        </FieldMessage>
        <p className="pt-1">
          {t(key ? "webAgents.choreKey" : "webAgents.choreNoKey")}
        </p>
      </section>
      <ChoreActivity work={data.work} picked={!!groups.length} />
    </>
  );
}
