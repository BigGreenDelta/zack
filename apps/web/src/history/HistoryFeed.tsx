import {
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { formatDate, type Language, t as translate } from "@zack/i18n";
import { memo, useMemo, useState } from "react";
import { useTokenEnd } from "../agents/BotToken";
import { type PlainKey, useLanguage, useT } from "../i18n";
import { readerZone } from "../i18n/zone";
import { errorText, op, opQuery } from "../lib/api";
import { useTaskIndex } from "../projects/data";
import { clockTime, toDate } from "../projects/time";
import { useAreaOn } from "../shell/areas";
import { useActors, useMe, useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { localDate, plusDays } from "../time/model";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { EmptyState } from "../ui/EmptyState";
import { FieldMessage } from "../ui/Input";
import { IconAgent, IconChevron, IconHistory, IconUndo } from "../ui/icons";
import { toast } from "../ui/Toast";
import { ChangeDetail } from "./ChangeDetail";
import { ChoreResult } from "./ChoreResult";
import {
  type Description,
  describe,
  fieldChange,
  type HistoryEvent,
  historyCredit,
  type Lookup,
  type Target,
  worthShowing,
} from "./describe";

import { type HistoryFilters, historyQuery } from "./queries";

const viaKey: Record<string, PlainKey> = {
  cli: "webHistory.viaCli",
  mcp: "webHistory.viaMcp",
  api: "webHistory.viaApi",
  slack: "webHistory.viaSlack",
  system: "webHistory.viaSystem",
};

export function dayLabel(day: string, now: Date, language: Language) {
  const today = localDate(now, readerZone());
  if (day === today) return translate(language, "dates.today");
  if (day === plusDays(today, -1))
    return translate(language, "dates.yesterday");
  const date = new Date(`${day}T12:00:00`);
  return formatDate(
    language,
    date,
    day.slice(0, 4) === today.slice(0, 4)
      ? { weekday: "short", day: "numeric", month: "short" }
      : { day: "numeric", month: "short", year: "numeric" },
  );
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
  const t = useT();
  const language = useLanguage();
  const actors = useActors();
  const me = useMe();
  const projects = useProjects();
  const [open, setOpen] = useState(false);
  const actor = event.actorId ? actors.byId.get(event.actorId) : undefined;
  const change = fieldChange(
    event,
    {
      actor: (id) => (typeof id === "string" ? actors.byId.get(id) : undefined),
      project: (id) =>
        typeof id === "string" ? projects.byId.get(id) : undefined,
    },
    language,
  );
  const agent = event.actorKind === "agent";
  const automatic = event.op === "sweep";
  const { target } = description;
  // Mirrors what history.revert refuses: a signed-in identity, push
  // subscriptions, agent runs, and source processing (drafts are rejected one
  // by one instead). No button that can only fail.
  const canRevert =
    !reverted &&
    event.undoable !== false &&
    (!["workspace_area", "workspace_settings"].includes(event.entity) ||
      me.role === "owner") &&
    (event.op !== "language.set" ||
      event.entity !== "actor" ||
      event.entityId === me.id) &&
    event.op !== "actor.provision" &&
    event.entity !== "push_subscription" &&
    event.entity !== "agent_run" &&
    (event.entity !== "source" || !!event.chore);
  // An automatic entry says so itself.
  const via = event.through
    ? t("botToken.through", { name: event.through })
    : !automatic && viaKey[event.via]
      ? t(viaKey[event.via])
      : undefined;
  const owner = event.forOwnerId && actors.byId.get(event.forOwnerId)?.name;
  const delegation =
    event.forOwnerId &&
    (owner
      ? t("taskHandover.forOwner", { owner })
      : t("taskHandover.forOwnPerson"));
  const name = automatic ? null : actor ? (
    <span
      className={cx(
        "font-medium",
        reverted ? "text-text-2" : "text-text",
        agent && "font-mono text-[13.5px]",
      )}
    >
      {historyCredit(event, language) ??
        (actor.kind === "agent" ? actor.handle : actor.name)}
    </span>
  ) : (
    <span className="font-medium text-text">
      {historyCredit(event, language) ??
        event.actor ??
        (event.via === "system" ? "Zack" : t("webHistory.someone"))}
    </span>
  );
  const tokenEnd = useTokenEnd(event.tokenEnds);
  const meta = [
    reverted && t("webHistory.revertedBadge"),
    description.detail,
    event.tokenEnds && t("botToken.until", { date: tokenEnd }),
    via,
  ].filter(Boolean);
  const showChange = t(
    open ? "webHistory.hideChange" : "webHistory.showChange",
  );
  return (
    <li
      className={cx(
        "group relative border-b border-line last:border-b-0",
        reverted && "opacity-[0.85]",
      )}
    >
      <div className="relative -mx-2 flex min-h-11 items-start gap-3 rounded-[8px] px-2 py-2.5 transition-colors duration-150 hover-fine:bg-fill-1">
        <time
          dateTime={toDate(event.at).toISOString()}
          suppressHydrationWarning
          className="w-11 shrink-0 pt-px text-meta tabular text-text-3"
        >
          {clockTime(event.at, language)}
        </time>
        <span className="mt-px shrink-0">
          {automatic || !actor ? (
            <span className="flex size-5 items-center justify-center rounded-full bg-fill-2 text-text-2">
              <IconHistory size={11} />
            </span>
          ) : agent ? (
            <span className="flex size-5 items-center justify-center rounded-[6px] bg-fill-2 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)]">
              <IconAgent size={11} />
            </span>
          ) : (
            <Avatar actor={actor} size="xs" me={actor.id === me.id} />
          )}
        </span>
        <div className="min-w-0 flex-1 text-[14.5px] leading-5">
          <p className="min-w-0 text-text-2">
            {name}
            {agent && !automatic && (
              <span className="sr-only"> {t("webHistory.agentTag")}</span>
            )}{" "}
            {target ? (
              <button
                type="button"
                onClick={() => onOpen(target)}
                className="touch-hit rounded-[4px] text-left text-text-2 underline decoration-line-strong decoration-1 underline-offset-[3px] outline-none transition-colors duration-150 hover-fine:text-text hover-fine:decoration-current focus-visible:outline-solid"
              >
                {event.forOwnerId && event.op === "task.stand"
                  ? t("taskHandover.updatedStand")
                  : description.text}
              </button>
            ) : (
              <span>
                {event.forOwnerId && event.op === "task.stand"
                  ? t("taskHandover.updatedStand")
                  : description.text}
              </span>
            )}
            {delegation && <span className="text-text-3"> · {delegation}</span>}
          </p>
          {meta.length > 0 && (
            <p className="mt-0.5 line-clamp-2 text-meta text-text-3">
              {meta.join(" · ")}
            </p>
          )}
          {event.chore && <ChoreResult chore={event.chore} />}
          {change && open && (
            <ChangeDetail change={change} className="mt-2 mb-0.5" />
          )}
        </div>
        {/* An undoable row shows its arrow at rest, as the subtitle promises. */}
        <span
          className={cx(
            "flex shrink-0 items-center gap-0.5 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100 pointer-coarse:opacity-100 max-sm:opacity-100 motion-reduce:transition-none",
            canRevert ? "opacity-75" : "opacity-0",
          )}
        >
          {change && (
            <button
              type="button"
              aria-expanded={open}
              aria-label={showChange}
              onClick={() => setOpen(!open)}
              className={cx(
                "press flex h-8 items-center gap-1 rounded-[8px] px-2 text-meta font-medium text-text-2 outline-none transition-[background-color,color,opacity] duration-150 group-hover:opacity-100 focus-visible:opacity-100 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid max-sm:size-11 max-sm:justify-center max-sm:px-0 pointer-coarse:h-11 pointer-coarse:opacity-100",
                !open && "opacity-0",
                open && "text-text",
              )}
            >
              <span className="max-sm:hidden">{t("webInbox.details")}</span>
              <IconChevron
                size={11}
                className={cx(
                  "transition-transform duration-150 motion-reduce:transition-none",
                  open && "rotate-90",
                )}
              />
            </button>
          )}
          {canRevert && (
            <button
              type="button"
              aria-label={t("webHistory.undoAction")}
              title={t("webHistory.undoAction")}
              onClick={() => onRevert(event)}
              className="press grid size-8 place-items-center rounded-[8px] text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid pointer-coarse:size-11"
            >
              <IconUndo size={14} />
            </button>
          )}
        </span>
      </div>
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
  const t = useT();
  const language = useLanguage();
  const client = useQueryClient();
  const revert = useMutation({
    mutationFn: (id: string) => op("history.revert", { id }),
    onSuccess: () => {
      toast(t("webHistory.revertedToast"));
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
      title={t("webHistory.undoDialogTitle")}
      description={sentence}
      className="w-[min(440px,calc(100vw-32px))]"
    >
      <div className="px-5 pt-3 pb-5">
        {revert.error && (
          <div className="mb-3">
            <FieldMessage>{errorText(revert.error, language)}</FieldMessage>
          </div>
        )}
        <p className="text-meta text-text-2">
          {t("webHistory.undoDialogBody")}
        </p>
        <div className="mt-5 flex justify-end gap-2">
          <Button
            variant="ghost"
            onClick={() => {
              revert.reset();
              onClose();
            }}
          >
            {t("webUi.cancel")}
          </Button>
          <Button
            variant="primary"
            disabled={revert.isPending}
            onClick={() => event && revert.mutate(event.id)}
          >
            {t("webHistory.undoAction")}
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
export function HistoryFeed(filters: HistoryFilters) {
  const {
    data,
    isPending,
    isError,
    error,
    hasNextPage,
    fetchNextPage,
    isFetchingNextPage,
  } = useInfiniteQuery(historyQuery(filters));
  const me = useMe();
  const person = me.kind === "human" ? me.id : (me.ownerId ?? undefined);
  const actors = useActors();
  const { byId: projects } = useProjects();
  const tasks = useTaskIndex();
  // Switched off, the area refuses the read; the history names it by number.
  const ideasOn = useAreaOn("ideas");
  const { data: ideaList } = useQuery({ ...ideaIndexQuery, enabled: ideasOn });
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
  const t = useT();
  const language = useLanguage();
  const [reverting, setReverting] = useState<HistoryEvent | null>(null);
  const [now] = useState(() => new Date());

  const events = useMemo(() => {
    const all = data?.pages.flat() ?? [];
    // A successful reveal or fetch records its attempt too; show the outcome once.
    return all.filter(
      (event, index) =>
        worthShowing(event) &&
        (event.keys?.action !== "attempt" ||
          !all
            .slice(Math.max(0, index - 3), index)
            .some(
              (newer) =>
                newer.actorId === event.actorId &&
                (newer.op === "key.fetch" || newer.op === "key.reveal"),
            )),
    );
  }, [data]);
  const lookup = useMemo<Lookup>(() => {
    const byId = new Map(events.map((e) => [e.id, e]));
    return {
      task: (id) => (typeof id === "string" ? tasks.get(id) : undefined),
      project: (id) => (typeof id === "string" ? projects.get(id) : undefined),
      actor: (id) => (typeof id === "string" ? actors.byId.get(id) : undefined),
      idea: (id) => (typeof id === "string" ? ideas.get(id) : undefined),
      event: (id) => byId.get(id),
      me: person,
      language,
    };
  }, [events, tasks, projects, actors, ideas, person, language]);
  const days = useMemo(() => {
    const groups = new Map<string, HistoryEvent[]>();
    for (const event of events) {
      const day = localDate(toDate(event.at), readerZone());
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
    else if (target.to === "saved")
      void navigate({ to: "/wiki/saved/$id", params: { id: target.id } });
    else
      void navigate({
        to: "/projekte/$slug",
        params: { slug: target.slug },
        search: target.timeline ? { tab: "timeline" } : {},
      });
  };

  if (isPending) return <div className="min-h-48" />;
  if (isError && !data)
    return <EmptyState>{errorText(error, language)}</EmptyState>;
  if (!days.length && !hasNextPage)
    return (
      <EmptyState hint={t("webHistory.emptyHint")}>
        {filters.query || filters.lastWeek
          ? t("webHistory.emptyFiltered")
          : filters.agentsOnly
            ? t("webHistory.emptyAgents")
            : t("webHistory.emptyAll")}
      </EmptyState>
    );

  const sentence = (event: HistoryEvent) => {
    const who = event.actorId ? actors.byId.get(event.actorId) : undefined;
    const name = who
      ? who.kind === "agent"
        ? who.handle
        : who.name
      : (event.actor ?? t("webHistory.someone"));
    const text = describe(event, lookup, language).text;
    return event.op === "sweep"
      ? text
      : `${historyCredit(event, language) ?? name} ${text}`;
  };

  return (
    <>
      <div className="flex flex-col gap-5">
        {days.map(([day, list]) => (
          <section
            key={day}
            aria-label={dayLabel(day, now, language)}
            className="[content-visibility:auto] [contain-intrinsic-size:auto_400px]"
          >
            <h2 className="border-b border-line pt-2 pb-1.5 text-[12.5px] font-semibold text-text-2">
              {dayLabel(day, now, language)}
            </h2>
            <ul className="flex flex-col">
              {list.map((event) => (
                <Entry
                  key={event.id}
                  event={event}
                  description={describe(event, lookup, language)}
                  reverted={event.reverted}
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
            {isFetchingNextPage
              ? t("webTasks.loading")
              : t("webHistory.loadOlder")}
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
