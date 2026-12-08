import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { HistoryFeed, HistoryFilter } from "../../history/HistoryFeed";
import { historyQuery } from "../../history/queries";
import { taskIndexQuery } from "../../projects/data";
import { useProjects } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { addDays, isoDate } from "../../tasks/model";
import { cx } from "../../ui/cx";
import { IconClose } from "../../ui/icons";

type HistorySearch = {
  von?: string;
  agents?: true;
  projekt?: string;
  ab?: string;
  bis?: string;
  zeit?: string;
};

const isoDayRe = /^\d{4}-\d{2}-\d{2}$/;

function historyPresets(now = new Date()) {
  const today = isoDate(now);
  const dow = now.getDay() || 7;
  const thisMon = addDays(now, 1 - dow);
  const lastMon = addDays(thisMon, -7);
  const lastSun = addDays(lastMon, 6);
  const monthStart = `${today.slice(0, 8)}01`;
  return [
    { id: "all", label: "Alle Zeiten", ab: undefined, bis: undefined },
    { id: "today", label: "Heute", ab: today, bis: today },
    { id: "week", label: "Diese Woche", ab: isoDate(thisMon), bis: today },
    {
      id: "last-week",
      label: "Letzte Woche",
      ab: isoDate(lastMon),
      bis: isoDate(lastSun),
    },
    { id: "month", label: "Dieser Monat", ab: monthStart, bis: today },
  ] as const;
}

const shortRangeDate = new Intl.DateTimeFormat("de-DE", {
  day: "numeric",
  month: "short",
});

function formatRangeLabel(ab?: string, bis?: string, zeit?: string) {
  if (zeit) return zeit;
  if (!ab && !bis) return null;
  if (ab && bis && ab === bis)
    return shortRangeDate.format(new Date(`${ab}T12:00:00`));
  if (ab && bis)
    return `${shortRangeDate.format(new Date(`${ab}T12:00:00`))} – ${shortRangeDate.format(new Date(`${bis}T12:00:00`))}`;
  if (ab) return `ab ${shortRangeDate.format(new Date(`${ab}T12:00:00`))}`;
  return `bis ${shortRangeDate.format(new Date(`${bis}T12:00:00`))}`;
}

export const Route = createFileRoute("/_app/verlauf")({
  validateSearch: (search: Record<string, unknown>): HistorySearch => ({
    ...(typeof search.von === "string" && /^[a-z0-9-]+$/.test(search.von)
      ? { von: search.von }
      : {}),
    ...(typeof search.projekt === "string" &&
    /^[a-z0-9][a-z0-9-]{0,79}$/.test(search.projekt)
      ? { projekt: search.projekt }
      : {}),
    ...(search.agents === true || search.agents === "1"
      ? { agents: true }
      : {}),
    ...(typeof search.ab === "string" && isoDayRe.test(search.ab)
      ? { ab: search.ab }
      : {}),
    ...(typeof search.bis === "string" && isoDayRe.test(search.bis)
      ? { bis: search.bis }
      : {}),
    ...(typeof search.zeit === "string" &&
    search.zeit.trim().length > 0 &&
    search.zeit.length <= 60
      ? { zeit: search.zeit.trim() }
      : {}),
  }),
  loaderDeps: ({ search }) => ({
    actor: search.von,
    agentsOnly: search.agents ?? false,
    project: search.projekt,
    from: search.ab,
    to: search.bis,
  }),
  loader: async ({ context, deps }) => {
    const { queryClient } = context;
    await Promise.all([
      queryClient.infiniteQuery(historyQuery(deps)).catch(() => null),
      queryClient.query(taskIndexQuery).catch(() => null),
    ]);
  },
  head: () => ({ meta: [{ title: "Verlauf · Zack" }] }),
  component: Verlauf,
});

function Verlauf() {
  const { von, agents = false, projekt, ab, bis, zeit } = Route.useSearch();
  const { list } = useProjects();
  const navigate = useNavigate({ from: Route.fullPath });
  const presets = historyPresets();
  const matchedPreset = presets.find((p) => p.ab === ab && p.bis === bis);
  const customRange = !matchedPreset ? formatRangeLabel(ab, bis, zeit) : null;
  const chip =
    "press flex h-[34px] items-center gap-1.5 rounded-full px-3 text-meta font-medium outline-none transition-colors duration-150 focus-visible:outline-solid pointer-coarse:h-11";
  return (
    <PageColumn>
      <PageHeader
        title="Verlauf"
        meta="Wer hat was geändert. Der Pfeil zurück nimmt eine Änderung zurück."
      />
      <div className="mb-3 flex flex-wrap items-center gap-2 px-3.5 max-sm:px-0">
        <select
          aria-label="Nach Projekt filtern"
          value={projekt ?? ""}
          className="select-capsule max-w-full"
          onChange={(event) => {
            const value = event.currentTarget.value;
            void navigate({
              search: (previous) => ({
                ...previous,
                projekt: value || undefined,
              }),
              replace: true,
            });
          }}
        >
          <option value="">Alle Projekte</option>
          {projekt && !list.some((item) => item.slug === projekt) && (
            <option value={projekt}>{projekt}</option>
          )}
          {list.map((item) => (
            <option key={item.id} value={item.slug}>
              {item.name}
            </option>
          ))}
        </select>
        {presets.map((preset) => {
          const active = matchedPreset?.id === preset.id;
          return (
            <button
              key={preset.id}
              type="button"
              aria-pressed={active}
              onClick={() =>
                void navigate({
                  search: (previous) => ({
                    ...previous,
                    ab: preset.ab,
                    bis: preset.bis,
                    zeit: undefined,
                  }),
                  replace: true,
                })
              }
              className={cx(
                chip,
                active
                  ? "bg-strom/20 text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.6)]"
                  : "bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:text-text",
              )}
            >
              {preset.label}
            </button>
          );
        })}
        {customRange && (
          <button
            type="button"
            onClick={() =>
              void navigate({
                search: (previous) => ({
                  ...previous,
                  ab: undefined,
                  bis: undefined,
                  zeit: undefined,
                }),
                replace: true,
              })
            }
            className={cx(
              chip,
              "bg-strom/20 text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.6)]",
            )}
          >
            {customRange}
            <IconClose size={12} className="text-text-2" />
          </button>
        )}
      </div>
      <HistoryFilter
        actor={von}
        agentsOnly={agents}
        onChange={(next) =>
          void navigate({
            search: (previous) => ({
              ...previous,
              von: next.actor,
              agents: next.agentsOnly || undefined,
            }),
            replace: true,
          })
        }
      />
      <HistoryFeed
        actor={von}
        agentsOnly={agents}
        project={projekt}
        from={ab}
        to={bis}
      />
    </PageColumn>
  );
}
