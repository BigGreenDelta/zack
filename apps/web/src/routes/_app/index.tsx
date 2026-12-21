import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link } from "@tanstack/react-router";
import { formatDate, type Translate, t as translate } from "@zack/i18n";
import { useMemo } from "react";
import { useLanguage, useT } from "../../i18n";
import { useShortcut } from "../../keyboard/registry";
import { opQuery } from "../../lib/api";
import { part } from "../../lib/part";
import { areasQuery, useAreaOn } from "../../shell/areas";
import { shellQueries, useInboxCount, useMe } from "../../shell/data";
import { FirstSteps } from "../../shell/FirstSteps";
import { useNewTask } from "../../shell/new-task";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useOpenTask, useShell } from "../../shell/shell-state";
import { useTranscriptPage } from "../../sources/TranscriptDrop";
import { useTaskActions } from "../../tasks/actions";
import { DayProgress } from "../../tasks/DayProgress";
import {
  isoDate,
  plannedLater,
  type TaskCard,
  type TaskFilter,
} from "../../tasks/model";
import { PulseFact } from "../../tasks/PulseFact";
import { doneTodayQuery, useTasks } from "../../tasks/queries";
import { TaskList, type TaskSection } from "../../tasks/TaskList";
import { localDate, monday } from "../../time/model";
import { TodayTime } from "../../time/Timer";
import { cx } from "../../ui/cx";
import { IconChevron, IconPlus } from "../../ui/icons";
import { Kbd } from "../../ui/Kbd";
import { MetaLine } from "../../ui/MetaLine";
import { StateRing } from "../../ui/StateRing";

const RoutinesPage = part(() =>
  import("../../asse/Routines").then((m) => m.RoutinesPage),
);

const heute: TaskFilter = {
  mine: true,
  statuses: ["todo", "doing", "review"],
  limit: 500,
};
/** The same list `/backlog` reads, so both share one cache entry. */
const later: TaskFilter = { statuses: ["backlog"], limit: 500 };

type HeuteSearch = { routinen?: true; spaeter?: true };

export const Route = createFileRoute("/_app/")({
  validateSearch: (search: Record<string, unknown>): HeuteSearch => ({
    ...(search.routinen === true ? { routinen: true } : {}),
    ...(search.spaeter === true ? { spaeter: true } : {}),
  }),
  loader: async ({ context: { queryClient } }) => {
    const areas = queryClient.getQueryData(areasQuery.queryKey);
    const me = queryClient.getQueryData(shellQueries.me.queryKey);
    await Promise.all([
      queryClient.query(opQuery("task.list", heute)),
      queryClient.query(doneTodayQuery).catch(() => null),
      me && areas?.some((area) => area.id === "time" && area.enabled)
        ? queryClient
            .query(opQuery("time.settings", {}))
            .then(({ timezone }) =>
              queryClient.query(
                opQuery("time.week", {
                  actor: me.handle,
                  week: monday(localDate(new Date(), timezone)),
                }),
              ),
            )
            .catch(() => null)
        : null,
    ]);
  },
  head: ({ match }) => ({
    meta: [
      { title: translate(match.context.language, "webRoutes.todayPageTitle") },
    ],
  }),
  component: Heute,
});

const started = (a: TaskCard, b: TaskCard) =>
  Number(b.status === "doing") - Number(a.status === "doing");

/** Soonest to expire first; tasks with a deadline after them, by date. */
function laterFirst(a: TaskCard, b: TaskCard) {
  if (Boolean(a.dueOn) !== Boolean(b.dueOn)) return a.dueOn ? 1 : -1;
  return a.dueOn && b.dueOn
    ? a.dueOn.localeCompare(b.dueOn)
    : (a.expiresAt ?? "").localeCompare(b.expiresAt ?? "");
}

/** Only committed work, with high priority and ongoing tasks first. */
function heuteSections(
  tasks: TaskCard[],
  today: string,
  t: Translate,
): TaskSection[] {
  const high = tasks.filter((item) => item.priority === "high");
  const rest = tasks.filter((item) => item.priority !== "high");
  const carry = rest.filter((item) => item.plannedOn && item.plannedOn < today);
  const now = rest.filter((item) => !carry.includes(item));
  return [
    { id: "high", tasks: [...high].sort(started) },
    { id: "today", tasks: [...now].sort(started) },
    {
      id: "carry",
      label: t("webRoutes.todayCarryOver"),
      tasks: [...carry].sort(started),
    },
  ];
}

function Heute() {
  const t = useT();
  useTranscriptPage();
  const language = useLanguage();
  const { routinen, spaeter } = Route.useSearch();
  const navigate = Route.useNavigate();
  const openTask = useOpenTask();
  const me = useMe();
  const backlog = useTasks(later).tasks;
  // Später: my own backlog, folded under today's list.
  const mine = useMemo(
    () =>
      backlog.filter((task) => task.assignee === me.handle).sort(laterFirst),
    [backlog, me.handle],
  );
  const today = isoDate(new Date());
  const all = useTasks(heute).tasks;
  // Planned for a later day: it shows up on that day, not before.
  const tasks = useMemo(
    () => all.filter((task) => !plannedLater(task, today)),
    [all, today],
  );
  const sections = useMemo(
    () => [
      ...heuteSections(tasks, today, t),
      ...(spaeter && mine.length
        ? [{ id: "later", label: t("nav.later"), tasks: mine }]
        : []),
    ],
    [tasks, today, t, spaeter, mine],
  );
  const toggleLater = () =>
    void navigate({
      search: (previous) => ({
        ...previous,
        spaeter: spaeter ? undefined : true,
      }),
      replace: true,
      resetScroll: false,
    });
  useLaterKeys(spaeter === true);
  const waiting = useInboxCount();
  const time = useAreaOn("time");
  // Everything of today finished, not simply nothing planned: say so.
  const { data: finished } = useQuery(doneTodayQuery);
  const caughtUp =
    !tasks.length &&
    (finished ?? []).some(
      (task) => isoDate(new Date(task.updatedAt)) === today,
    );
  return (
    <PageColumn>
      <PageHeader
        title={t("nav.today")}
        actions={
          <Link
            to="/"
            search={(previous) => ({
              ...previous,
              routinen: routinen ? undefined : true,
            })}
            className="press -mr-2 flex min-h-9 items-center rounded-full px-2 text-meta font-medium text-text-2 outline-none transition-colors duration-150 ease-[var(--ease-out)] hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-11 max-md:text-text"
          >
            {routinen ? t("shell.goToday") : t("webRoutes.todayRoutines")}
          </Link>
        }
        meta={
          <MetaLine>
            {/* Server and browser may sit in different time zones around midnight. */}
            <time suppressHydrationWarning>
              {formatDate(language, new Date(), {
                weekday: "long",
                day: "numeric",
                month: "long",
              })}
            </time>
            <DayProgress open={tasks.length} />
            <PulseFact />
            {time && <TodayTime />}
          </MetaLine>
        }
      />
      {routinen ? (
        <div className="asse">
          <RoutinesPage openTask={openTask} />
        </div>
      ) : (
        <>
          <FirstSteps />
          <TaskList
            sections={sections}
            hideAssignee
            empty={
              caughtUp ? (
                <span className="rise-in flex flex-col items-center">
                  <span className="mb-3">
                    <StateRing state="done" size={44} />
                  </span>
                  <span className="text-[22px] leading-7 font-semibold text-text">
                    {t("webInbox.allDone")}
                  </span>
                </span>
              ) : (
                t("webRoutes.todayEmpty")
              )
            }
            emptyHint={
              waiting > 0 ? (
                <Link
                  to="/inbox"
                  className="text-text underline underline-offset-4"
                >
                  {t("inbox.waiting", { count: waiting })}
                </Link>
              ) : undefined
            }
          />
          <QuickAdd />
          <LaterToggle
            open={spaeter === true}
            count={mine.length}
            onToggle={toggleLater}
          />
        </>
      )}
    </PageColumn>
  );
}

/** On Heute, a selected task from Später moves with the Backlog's keys. */
function useLaterKeys(enabled: boolean) {
  const t = useT();
  const shell = useShell();
  const actions = useTaskActions();
  const on = (run: (task: TaskCard) => void) => () => {
    const task = shell.selected;
    if (task?.status === "backlog") run(task);
  };
  useShortcut(
    "task.today",
    on((task) => actions.setStatus(task, "todo", t("webTasks.movedToToday"))),
    { enabled },
  );
  useShortcut(
    "task.extend",
    on((task) => void actions.extend(task)),
    { enabled },
  );
  useShortcut(
    "task.drop",
    on((task) => actions.setStatus(task, "trash", t("webTasks.dropTask"))),
    { enabled },
  );
}

/**
 * The list's own last line: one click (or C) and the composer is open, so a
 * thought costs a second. It looks like the row it will become, only empty.
 */
function QuickAdd() {
  const t = useT();
  const newTask = useNewTask();
  return (
    <button
      type="button"
      onClick={() => newTask()}
      className="group mt-1 grid min-h-[52px] w-full grid-cols-[22px_minmax(0,1fr)_auto] items-center gap-x-3.5 rounded-card py-1.5 pr-3 pl-4 text-left outline-none transition-[background-color,scale] duration-150 ease-out hover-fine:bg-fill-1 active:scale-[0.99] active:bg-fill-1 focus-visible:outline-2 focus-visible:outline-strom max-sm:min-h-[56px] max-sm:grid-cols-[28px_minmax(0,1fr)_auto] max-sm:gap-x-3 max-sm:rounded-[18px] max-sm:pl-3.5"
    >
      <span
        aria-hidden="true"
        className="grid size-5 place-items-center justify-self-center rounded-full border border-dashed border-contrast/30 text-text-3 transition-colors duration-150 group-hover:border-contrast/50 group-hover:text-text-2"
      >
        <IconPlus size={11} />
      </span>
      <span className="truncate text-title text-text-3 transition-colors duration-150 group-hover:text-text-2 max-sm:text-[17px]">
        {t("capture.titlePlaceholder")}
      </span>
      <Kbd
        shortcut="newTask"
        className="opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-visible:opacity-100"
      />
    </button>
  );
}

/**
 * The fold under today's list: what you put off for later, opened in place.
 * Everyone's backlog and the trash stay one link away on `/backlog`.
 */
function LaterToggle({
  open,
  count,
  onToggle,
}: {
  open: boolean;
  count: number;
  onToggle: () => void;
}) {
  const t = useT();
  return (
    <div className="mt-4 flex items-center gap-2 border-t border-line pt-3">
      {/* Nothing put off: no fold to open, only the way to the backlog. */}
      {(count > 0 || open) && (
        <button
          type="button"
          aria-expanded={open}
          onClick={onToggle}
          className="press -ml-2 flex min-h-9 items-center gap-1.5 rounded-full px-2 text-meta font-medium text-text-2 outline-none transition-colors duration-150 ease-[var(--ease-out)] hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-11"
        >
          <IconChevron
            size={12}
            className={cx(
              "transition-transform duration-150 ease-[var(--ease-out)]",
              open && "rotate-90",
            )}
          />
          {open ? t("nav.laterHide") : t("nav.later")}
          <span className="tabular font-normal text-text-3">{count}</span>
        </button>
      )}
      <Link
        to="/backlog"
        className="ml-auto flex min-h-9 items-center rounded-full px-2 text-meta text-text-2 outline-none transition-colors duration-150 ease-[var(--ease-out)] hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-11"
      >
        {t("nav.laterOpenBacklog")}
      </Link>
    </div>
  );
}
