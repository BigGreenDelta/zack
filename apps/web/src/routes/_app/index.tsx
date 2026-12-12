import { createFileRoute, Link } from "@tanstack/react-router";
import { formatDate, type Translate, t as translate } from "@zack/i18n";
import { useMemo } from "react";
import { RoutinesPage } from "../../asse/Routines";
import { useLanguage, useT } from "../../i18n";
import { opQuery } from "../../lib/api";
import { areasQuery } from "../../shell/areas";
import { shellQueries, useInboxCount } from "../../shell/data";
import { FirstSteps } from "../../shell/FirstSteps";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useOpenTask } from "../../shell/shell-state";
import { useTranscriptPage } from "../../sources/TranscriptDrop";
import { DayBar, doneTodayQuery } from "../../tasks/DayBar";
import {
  isoDate,
  plannedLater,
  type TaskCard,
  type TaskFilter,
} from "../../tasks/model";
import { useTasks } from "../../tasks/queries";
import { TaskList, type TaskSection } from "../../tasks/TaskList";
import { localDate, monday } from "../../time/model";

const heute: TaskFilter = {
  mine: true,
  statuses: ["todo", "doing", "review"],
  limit: 500,
};

export const Route = createFileRoute("/_app/")({
  validateSearch: (search: Record<string, unknown>): { routinen?: true } =>
    search.routinen === true ? { routinen: true } : {},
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
  const { routinen } = Route.useSearch();
  const openTask = useOpenTask();
  const today = isoDate(new Date());
  const all = useTasks(heute).tasks;
  // Planned for a later day: it shows up on that day, not before.
  const tasks = useMemo(
    () => all.filter((task) => !plannedLater(task, today)),
    [all, today],
  );
  const sections = useMemo(
    () => heuteSections(tasks, today, t),
    [tasks, today, t],
  );
  const waiting = useInboxCount();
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
            className="text-meta text-text-2"
          >
            {routinen ? t("shell.goToday") : t("webRoutes.todayRoutines")}
          </Link>
        }
        meta={
          // Server and browser may sit in different time zones around midnight.
          <time suppressHydrationWarning>
            {formatDate(language, new Date(), {
              weekday: "long",
              day: "numeric",
              month: "long",
            })}
          </time>
        }
        aside={<DayBar open={tasks} />}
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
            empty={t("webRoutes.todayEmpty")}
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
        </>
      )}
    </PageColumn>
  );
}
