import { createFileRoute } from "@tanstack/react-router";
import { viewOf } from "@zack/core/view";
import { t as translate } from "@zack/i18n";
import { opQuery } from "../../lib/api";
import { useView } from "../../settings/view";
import { areasQuery } from "../../shell/areas";
import { shellQueries } from "../../shell/data";
import { showsDay } from "../../shell/start";
import { useTranscriptPage } from "../../sources/TranscriptDrop";
import { dayFilter, MyDay } from "../../tasks/MyDay";
import { doneTodayQuery } from "../../tasks/queries";
import { Start } from "../../tasks/Start";
import { localDate, monday } from "../../time/model";

type StartSearch = {
  /** Only the tasks of this person or agent: their desk was pressed. */
  wer?: string;
  /** My day, with its routines or its backlog; everybody's work. Neither: as chosen. */
  heute?: true;
  alle?: true;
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
      ...(!day && search.alle === true ? { alle: true } : {}),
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
        title: showsDay(match.search, viewOf(match.context.choices).start)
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
  const search = Route.useSearch();
  const { start } = useView();
  return showsDay(search, start) ? <MyDay /> : <Start who={search.wer} />;
}
