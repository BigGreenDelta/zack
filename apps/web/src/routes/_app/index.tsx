import { createFileRoute } from "@tanstack/react-router";
import { t as translate } from "@zack/i18n";
import { opQuery } from "../../lib/api";
import { areasQuery } from "../../shell/areas";
import { shellQueries } from "../../shell/data";
import { useTranscriptPage } from "../../sources/TranscriptDrop";
import { dayFilter, MyDay } from "../../tasks/MyDay";
import { doneTodayQuery } from "../../tasks/queries";
import { Start } from "../../tasks/Start";
import { localDate, monday } from "../../time/model";

type StartSearch = {
  /** Only the tasks of this person or agent: their desk was pressed. */
  wer?: string;
  /** My day instead of everybody's work, with its routines or its backlog. */
  heute?: true;
  routinen?: true;
  spaeter?: true;
};

export const Route = createFileRoute("/_app/")({
  validateSearch: (search: Record<string, unknown>): StartSearch => {
    const day =
      search.heute === true ||
      search.routinen === true ||
      search.spaeter === true;
    return {
      ...(!day &&
      typeof search.wer === "string" &&
      /^[a-z0-9][a-z0-9-]{0,79}$/.test(search.wer)
        ? { wer: search.wer }
        : {}),
      ...(day ? { heute: true } : {}),
      ...(search.routinen === true ? { routinen: true } : {}),
      ...(search.spaeter === true ? { spaeter: true } : {}),
    };
  },
  loaderDeps: ({ search }) => ({ day: search.heute }),
  loader: async ({ context: { queryClient }, deps }) => {
    if (!deps.day) return;
    const areas = queryClient.getQueryData(areasQuery.queryKey);
    const me = queryClient.getQueryData(shellQueries.me.queryKey);
    await Promise.all([
      queryClient.query(opQuery("task.list", dayFilter)),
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
      {
        title: match.search.heute
          ? translate(match.context.language, "webRoutes.todayPageTitle")
          : translate(match.context.language, "webIdeas.zack", {
              value: translate(match.context.language, "nav.tasks"),
            }),
      },
    ],
  }),
  component: Home,
});

function Home() {
  useTranscriptPage();
  const { heute, wer } = Route.useSearch();
  return heute ? <MyDay /> : <Start who={wer} />;
}
