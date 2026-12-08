import {
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { memo, useMemo, useState } from "react";
import { errorText, op, opQuery } from "../lib/api";
import { useTaskIndex } from "../projects/data";
import { clockTime, toDate } from "../projects/time";
import { useActors, useMe, useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { isoDate } from "../tasks/model";
import { ActorName, Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { EmptyState } from "../ui/EmptyState";
import { FieldMessage } from "../ui/Input";
import { IconChevron, IconHistory, IconSpark, IconUndo } from "../ui/icons";
import { toast } from "../ui/Toast";
import { ChangeDetail } from "./ChangeDetail";
import {
  type Description,
  describe,
  fieldChange,
  type HistoryEvent,
  type Lookup,
  type Target,
} from "./describe";

import { type HistoryFilters, historyQuery } from "./queries";

const viaLabel: Record<string, string> = {
  cli: "über die CLI",
  mcp: "über MCP",
  api: "über die API",
  slack: "über Slack",
  system: "automatisch",
};

const dayFormat = new Intl.DateTimeFormat("de-DE", {
  weekday: "long",
  day: "numeric",
  month: "long",
});
const dayFormatYear = new Intl.DateTimeFormat("de-DE", {
  weekday: "long",
  day: "numeric",
  month: "long",
  year: "numeric",
});
function dayLabel(day: string, now: Date) {
  if (day === isoDate(now)) return "Heute";
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (day === isoDate(yesterday)) return "Gestern";
  const date = new Date(`${day}T12:00:00`);
  return (
    date.getFullYear() === now.getFullYear() ? dayFormat : dayFormatYear
  ).format(date);
}

type EntryProps = {
  event: HistoryEvent;
  description: Description;
  reverted: boolean;
  onOpen: (target: Target) => void;
  onRevert: (event: HistoryEvent) => void;
};

const Entry = memo(function Entry({
  event,
  description,
  reverted,
  onOpen,
  onRevert,
}: EntryProps) {
  const actors = useActors();
  const me = useMe();
  const projects = useProjects();
  const [open, setOpen] = useState(false);
  const actor = event.actorId ? actors.byId.get(event.actorId) : undefined;
  const change = fieldChange(event, {
    actor: (id) => (typeof id === "string" ? actors.byId.get(id) : undefined),
    project: (id) =>
      typeof id === "string" ? projects.byId.get(id) : undefined,
  });
  const agent = event.actorKind === "agent";
  const automatic = event.op === "sweep";
  const { target } = description;
  // Mirrors what history.revert refuses: a signed-in identity, push
  // subscriptions, agent runs, and source processing (drafts are rejected one
  // by one instead). No button that can only fail.
  const canRevert =
    !reverted &&
    event.op !== "actor.provision" &&
    event.entity !== "push_subscription" &&
    event.entity !== "agent_run" &&
    event.entity !== "source";
  const via = viaLabel[event.via];
  const line = (
    <>
      <span className={reverted ? "text-text-2" : "text-text"}>
        {!automatic && actor && (
          <ActorName
            actor={actor}
            className="mr-1 align-baseline font-medium"
          />
        )}
        {!automatic && !actor && (
          <span className="mr-1 font-medium">{event.actor ?? "Jemand"}</span>
        )}
        {description.text}
      </span>
      {(description.detail || via || reverted) && (
        <span className="mt-0.5 block line-clamp-2 text-meta text-text-3">
          {reverted && (
            <span className="text-text-2">rückgängig gemacht · </span>
          )}
          {description.detail}
          {description.detail && via && " · "}
          {via}
        </span>
      )}
    </>
  );
  return (
    <li
      className={cx(
        "group relative flex items-start gap-3 rounded-[14px] py-2.5 pr-2 pl-3.5 transition-colors duration-150 hover-fine:bg-fill-1",
        agent &&
          "before:absolute before:top-3 before:bottom-3 before:left-0 before:w-0.5 before:rounded-full before:[background:var(--schimmer-line)]",
        reverted && "opacity-[0.85]",
      )}
    >
      <span className="mt-0.5 shrink-0">
        {automatic || !actor ? (
          <span className="flex size-[26px] items-center justify-center rounded-full bg-fill-2 text-text-2">
            <IconHistory size={13} />
          </span>
        ) : (
          <Avatar actor={actor} size="sm" me={actor.id === me.id} />
        )}
      </span>
      <div className="min-w-0 flex-1">
        {target ? (
          <button
            type="button"
            onClick={() => onOpen(target)}
            className="w-full text-left text-body outline-none after:absolute after:inset-0 after:rounded-card focus-visible:after:outline-2 focus-visible:after:outline-strom"
          >
            {line}
          </button>
        ) : (
          <div className="text-body">{line}</div>
        )}
        {change && open && <ChangeDetail change={change} className="mt-1.5" />}
      </div>
      {change && (
        <button
          type="button"
          aria-expanded={open}
          aria-label={open ? "Änderung ausblenden" : "Änderung zeigen"}
          title={open ? "Änderung ausblenden" : "Änderung zeigen"}
          onClick={() => setOpen(!open)}
          className="press relative z-10 -my-0.5 flex size-7 shrink-0 items-center justify-center rounded-full text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-3 hover-fine:text-text focus-visible:outline-solid max-sm:size-11 pointer-coarse:size-11"
        >
          <IconChevron
            size={12}
            className={cx(
              "transition-transform duration-150",
              open && "rotate-90",
            )}
          />
        </button>
      )}
      <time
        dateTime={toDate(event.at).toISOString()}
        suppressHydrationWarning
        className="mt-0.5 shrink-0 text-meta tabular text-text-3"
      >
        {clockTime(event.at)}
      </time>
      <span className="flex w-7 shrink-0 justify-center max-sm:w-11 pointer-coarse:w-11">
        {canRevert && (
          <Button
            variant="ghost"
            size="sm"
            square
            aria-label="Rückgängig machen"
            title="Rückgängig machen"
            icon={<IconUndo size={14} />}
            onClick={() => onRevert(event)}
            className="relative z-10 -my-0.5 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 max-sm:size-11 max-sm:opacity-100 pointer-coarse:size-11 pointer-coarse:opacity-100"
          />
        )}
      </span>
    </li>
  );
});

function RevertDialog({
  event,
  sentence,
  onClose,
}: {
  event: HistoryEvent | null;
  sentence: string;
  onClose: () => void;
}) {
  const client = useQueryClient();
  const revert = useMutation({
    mutationFn: (id: string) => op("history.revert", { id }),
    onSuccess: () => {
      toast("Rückgängig gemacht.");
      onClose();
    },
    onSettled: () => client.invalidateQueries({ queryKey: ["op"] }),
  });
  return (
    <Dialog
      open={event !== null}
      onOpenChange={(open) => {
        if (!open) {
          revert.reset();
          onClose();
        }
      }}
      title="Rückgängig machen?"
      description={sentence}
      className="w-[min(440px,calc(100vw-32px))]"
    >
      <div className="px-5 pt-3 pb-5">
        {revert.error && (
          <div className="mb-3">
            <FieldMessage>{errorText(revert.error)}</FieldMessage>
          </div>
        )}
        <p className="text-meta text-text-2">
          Der vorherige Zustand wird wiederhergestellt. Das steht danach selbst
          im Verlauf.
        </p>
        <div className="mt-5 flex justify-end gap-2">
          <Button
            variant="ghost"
            onClick={() => {
              revert.reset();
              onClose();
            }}
          >
            Abbrechen
          </Button>
          <Button
            variant="primary"
            disabled={revert.isPending}
            onClick={() => event && revert.mutate(event.id)}
          >
            Rückgängig machen
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

const ideaIndexQuery = opQuery("idea.list", {
  archived: true,
  drafts: true,
  limit: 500,
});

/**
 * The audit trail, newest first, grouped by day. Humans and agents look
 * different; every entry can be opened and reverted.
 */
export function HistoryFeed({ actor, project, agentsOnly }: HistoryFilters) {
  const {
    data,
    isPending,
    isError,
    error,
    hasNextPage,
    fetchNextPage,
    isFetchingNextPage,
  } = useInfiniteQuery(historyQuery({ actor, project, agentsOnly }));
  const actors = useActors();
  const { byId: projects } = useProjects();
  const tasks = useTaskIndex();
  const { data: ideaList } = useQuery(ideaIndexQuery);
  const ideas = useMemo(
    () =>
      new Map<string, { num: number; title: string }>(
        (ideaList ?? []).map((item) => [
          item.id,
          { num: item.num, title: item.title },
        ]),
      ),
    [ideaList],
  );
  const openTask = useOpenTask();
  const navigate = useNavigate();
  const [reverting, setReverting] = useState<HistoryEvent | null>(null);
  const [now] = useState(() => new Date());

  const events = useMemo(() => data?.pages.flat() ?? [], [data]);
  const lookup = useMemo<Lookup>(() => {
    const byId = new Map(events.map((e) => [e.id, e]));
    return {
      task: (id) => (typeof id === "string" ? tasks.get(id) : undefined),
      project: (id) => (typeof id === "string" ? projects.get(id) : undefined),
      actor: (id) => (typeof id === "string" ? actors.byId.get(id) : undefined),
      idea: (id) => (typeof id === "string" ? ideas.get(id) : undefined),
      event: (id) => byId.get(id),
    };
  }, [events, tasks, projects, actors, ideas]);
  const revertedIds = useMemo(
    () => new Set(events.map((e) => e.revertsId).filter(Boolean)),
    [events],
  );
  const days = useMemo(() => {
    const groups = new Map<string, HistoryEvent[]>();
    for (const event of events) {
      const day = isoDate(toDate(event.at));
      groups.set(day, [...(groups.get(day) ?? []), event]);
    }
    return [...groups];
  }, [events]);

  const onOpen = (target: Target) => {
    if (target.to === "task") openTask(target.num);
    else if (target.to === "doc")
      void navigate({ to: "/wiki/$slug", params: { slug: target.slug } });
    else if (target.to === "idea")
      void navigate({ to: "/ideen/$ref", params: { ref: `I-${target.num}` } });
    else
      void navigate({
        to: "/projekte/$slug",
        params: { slug: target.slug },
        search: target.timeline ? { tab: "timeline" } : {},
      });
  };

  if (isPending) return <div className="min-h-48" />;
  if (isError && !data) return <EmptyState>{errorText(error)}</EmptyState>;
  if (!days.length)
    return (
      <EmptyState hint="Jede Änderung, auch von Agents, landet hier. Fast alles lässt sich zurücknehmen.">
        {agentsOnly ? "Keine Änderungen von Agents." : "Noch nichts passiert."}
      </EmptyState>
    );

  const sentence = (event: HistoryEvent) => {
    const who = event.actorId ? actors.byId.get(event.actorId) : undefined;
    const name = who
      ? who.kind === "agent"
        ? who.handle
        : who.name
      : (event.actor ?? "Jemand");
    const text = describe(event, lookup).text;
    return event.op === "sweep" ? text : `${name} ${text}`;
  };

  return (
    <>
      <div className="flex flex-col gap-6">
        {days.map(([day, list]) => (
          <section
            key={day}
            aria-label={dayLabel(day, now)}
            className="[content-visibility:auto] [contain-intrinsic-size:auto_400px]"
          >
            <h2 className="px-3.5 pb-1.5 text-eyebrow font-semibold text-text-2">
              {dayLabel(day, now)}
            </h2>
            <ul className="flex flex-col gap-0.5">
              {list.map((event) => (
                <Entry
                  key={event.id}
                  event={event}
                  description={describe(event, lookup)}
                  reverted={revertedIds.has(event.id)}
                  onOpen={onOpen}
                  onRevert={setReverting}
                />
              ))}
            </ul>
          </section>
        ))}
      </div>
      <div className="mt-6 flex justify-center">
        {hasNextPage && (
          <Button
            variant="ghost"
            disabled={isFetchingNextPage}
            onClick={() => void fetchNextPage()}
          >
            {isFetchingNextPage ? "Lädt …" : "Ältere laden"}
          </Button>
        )}
      </div>
      <RevertDialog
        event={reverting}
        sentence={reverting ? sentence(reverting) : ""}
        onClose={() => setReverting(null)}
      />
    </>
  );
}

/** Avatar toggles for every actor, plus "Nur Agents". */
export function HistoryFilter({
  actor,
  agentsOnly,
  onChange,
}: {
  actor?: string;
  agentsOnly: boolean;
  onChange: (next: { actor?: string; agentsOnly: boolean }) => void;
}) {
  const actors = useActors();
  const me = useMe();
  const people = [...actors.humans, ...actors.agents].filter(
    (a) => !agentsOnly || a.kind === "agent",
  );
  const chip =
    "press flex h-[34px] items-center gap-1.5 rounded-full px-3.5 text-meta font-medium outline-none transition-colors duration-150 focus-visible:outline-solid pointer-coarse:h-[38px]";
  return (
    <div className="mb-6 flex flex-wrap items-center gap-2 px-3.5 max-sm:px-0">
      <button
        type="button"
        aria-pressed={!actor && !agentsOnly}
        onClick={() => onChange({ agentsOnly: false })}
        className={cx(
          chip,
          !actor && !agentsOnly
            ? "bg-strom/20 text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.6)]"
            : "bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:text-text",
        )}
      >
        Alle
      </button>
      <button
        type="button"
        aria-pressed={agentsOnly}
        onClick={() =>
          onChange({
            agentsOnly: !agentsOnly,
            actor:
              actor && actors.byHandle.get(actor)?.kind === "agent"
                ? actor
                : undefined,
          })
        }
        className={cx(
          chip,
          agentsOnly
            ? "bg-strom/20 text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.6)]"
            : "bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:text-text",
        )}
      >
        <IconSpark size={12} className="text-[#b9a8ff]" />
        Nur Agents
      </button>
      <span aria-hidden="true" className="mx-1 h-5 w-px bg-line" />
      <fieldset className="flex flex-wrap items-center gap-1">
        <legend className="sr-only">Nach Person filtern</legend>
        {people.map((person) => {
          const on = actor === person.handle;
          return (
            <button
              key={person.id}
              type="button"
              aria-pressed={on}
              title={person.kind === "agent" ? person.handle : person.name}
              onClick={() =>
                onChange({ actor: on ? undefined : person.handle, agentsOnly })
              }
              className={cx(
                "press flex size-[34px] items-center justify-center rounded-full outline-none transition-[opacity,background-color,box-shadow] duration-150 focus-visible:outline-solid pointer-coarse:size-[38px]",
                on
                  ? "bg-strom/20 shadow-[inset_0_0_0_1.5px_rgb(111_157_255/0.7)]"
                  : actor
                    ? "opacity-45 hover-fine:opacity-100"
                    : "hover-fine:bg-fill-2",
              )}
            >
              <Avatar actor={person} size="sm" me={person.id === me.id} />
            </button>
          );
        })}
      </fieldset>
    </div>
  );
}
