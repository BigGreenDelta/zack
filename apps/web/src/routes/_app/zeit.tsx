import { createFileRoute, Link } from "@tanstack/react-router";
import { useMe } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useTimeSettings } from "../../time/actions";
import { BillingView } from "../../time/Billing";
import { CalendarView } from "../../time/Calendar";
import { DayView } from "../../time/Day";
import { localDate, monday } from "../../time/model";
import { ReportView } from "../../time/Report";
import { TeamTime } from "../../time/TeamTime";
import { useTimer } from "../../time/Timer";
import { TimeSettingsButton } from "../../time/TimeSettings";
import { WeekView } from "../../time/Week";
import { Button } from "../../ui/Button";
import { IconClock } from "../../ui/icons";

const tabs = [
  { id: "tag", label: "Tag" },
  { id: "woche", label: "Woche" },
  { id: "kalender", label: "Kalender" },
  { id: "auswertung", label: "Auswertung" },
  { id: "team", label: "Team", owner: true },
  { id: "abrechnung", label: "Abrechnung", owner: true },
] as const;
export type TimeTab = (typeof tabs)[number]["id"];
type TimeSearch = { tab?: TimeTab; week?: string; person?: string };

export const Route = createFileRoute("/_app/zeit")({
  validateSearch: (search: Record<string, unknown>): TimeSearch => ({
    tab: tabs.find(({ id }) => id === search.tab)?.id,
    week:
      typeof search.week === "string" &&
      /^\d{4}-\d{2}-\d{2}$/.test(search.week) &&
      Number.isFinite(Date.parse(search.week))
        ? monday(search.week)
        : undefined,
    person: typeof search.person === "string" ? search.person : undefined,
  }),
  head: () => ({ meta: [{ title: "Zeit · Zack" }] }),
  component: Zeit,
});

function Zeit() {
  const timer = useTimer();
  const me = useMe();
  const { zone } = useTimeSettings();
  const search = Route.useSearch();
  const navigate = Route.useNavigate();
  const today = timer?.today ?? localDate(new Date(), zone);
  const week = search.week ?? monday(today);
  const owner = me.role === "owner";
  const visible = tabs.filter((item) => !("owner" in item) || owner);
  const tab = visible.find(({ id }) => id === search.tab)?.id ?? "tag";
  const setWeek = (next: string) => {
    void navigate({
      search: (previous) => ({
        ...previous,
        week: next === monday(today) ? undefined : next,
      }),
      resetScroll: false,
    });
  };
  return (
    <PageColumn wide>
      <PageHeader
        title="Zeit"
        actions={
          <>
            <Button
              variant="secondary"
              className={timer?.entry ? "max-md:hidden" : undefined}
              icon={<IconClock size={17} />}
              onClick={timer?.entry ? timer.stop : timer?.openStart}
            >
              {timer?.entry ? "Timer stoppen" : "Timer starten"}
            </Button>
            <TimeSettingsButton />
          </>
        }
      />
      <nav
        aria-label="Zeitansichten"
        className="mb-5 flex gap-1 overflow-x-auto border-b border-line max-sm:justify-between max-sm:gap-0"
      >
        {visible.map(({ id, label }) => (
          <Link
            key={id}
            to="/zeit"
            search={{ tab: id, week: search.week }}
            aria-current={tab === id ? "page" : undefined}
            className={`flex min-h-11 shrink-0 items-center border-b-2 px-3 text-[15px] font-medium max-sm:px-[3px] max-sm:text-[12.5px] ${tab === id ? "border-strom text-text" : "border-transparent text-text-2"}`}
          >
            {label}
          </Link>
        ))}
      </nav>
      {tab === "kalender" && (
        <CalendarView week={week} setWeek={setWeek} today={today} />
      )}
      {tab === "team" && (
        <TeamTime
          today={today}
          openReview={
            search.person && search.week
              ? { actor: search.person, week: search.week }
              : undefined
          }
        />
      )}
      {tab === "abrechnung" && <BillingView today={today} />}
      {tab === "auswertung" && <ReportView today={today} />}
      {tab === "tag" && (
        <DayView key={week} week={week} setWeek={setWeek} today={today} />
      )}
      {tab === "woche" &&
        (me.role === "owner" && search.person && search.person !== me.handle ? (
          <WeekView
            week={week}
            setWeek={setWeek}
            today={today}
            actor={search.person}
          />
        ) : (
          <WeekView week={week} setWeek={setWeek} today={today} />
        ))}
    </PageColumn>
  );
}
