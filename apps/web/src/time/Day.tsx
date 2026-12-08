import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { useId, useState } from "react";
import { errorText, opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input } from "../ui/Input";
import { IconMore, IconPlay, IconPlus } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { AbsencesPanel } from "./Absences";
import { useTimeSettings, useTimeWrite } from "./actions";
import { BulkEditSection } from "./BulkEdit";
import { DaySuggestions } from "./DaySuggestions";
import { EntryForm } from "./EntryForm";
import { FavouritesStrip } from "./Favourites";
import {
  clockTime,
  dateTime,
  dayLabel,
  duration,
  type Entry,
  entryLabel,
  type Finding,
  findingText,
  freezeReason,
  localDate,
  localInput,
  monday,
  plusDays,
  weekNumber,
} from "./model";
import { useTimer } from "./Timer";
import { CapacityBar, PeriodNav, Quiet, TimeSection } from "./ui";

export function DayView({
  week,
  setWeek,
  today,
}: {
  week: string;
  setWeek: (week: string) => void;
  today: string;
}) {
  const me = useMe();
  const client = useQueryClient();
  const { config, zone } = useTimeSettings();
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<
    Map<string, { day: string; entry: Entry }>
  >(() => new Map());
  const end = plusDays(week, 6);
  const query = opQuery("time.list", {
    actor: me.handle,
    from: week,
    to: end,
    limit: 500,
  });
  const result = useQuery(query);
  const grid = useQuery(opQuery("time.week", { week })).data;
  const audit = useQuery(
    opQuery("time.audit", { from: week, to: end, actor: me.handle }),
  ).data;
  const byDay = new Map<string, Entry[]>();
  const entries = new Map(
    (result.data?.entries ?? []).map((entry) => [entry.id, entry]),
  );
  for (const { entry } of editing.values())
    if (!entries.has(entry.id)) entries.set(entry.id, entry);
  for (const entry of entries.values()) {
    const day = localDate(entry.startedAt, zone);
    const key = editing.get(entry.id)?.day ?? (day < week ? week : day);
    const group = byDay.get(key) ?? [];
    group.push(entry);
    byDay.set(key, group);
  }
  if (today >= week && today <= end && !byDay.has(today)) byDay.set(today, []);
  const capacity =
    grid?.capacitySeconds.reduce((sum, day) => sum + day, 0) ?? 0;
  const optimisticDelete = (id: string) => {
    const prior = client.getQueryData(query.queryKey);
    client.setQueryData(
      query.queryKey,
      (current: OpOutput<"time.list"> | undefined) =>
        current && {
          ...current,
          entries: current.entries.filter((entry) => entry.id !== id),
        },
    );
    return () => {
      client.setQueryData(query.queryKey, prior);
    };
  };
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <PeriodNav
          label={`KW ${weekNumber(week)} · ${dayLabel(week)} – ${dayLabel(end)}`}
          onBack={() => setWeek(plusDays(week, -7))}
          onNext={() => setWeek(plusDays(week, 7))}
          onToday={
            week !== monday(today) ? () => setWeek(monday(today)) : undefined
          }
        />
        <Button
          variant="primary"
          icon={<IconPlus size={16} />}
          onClick={() => setAdding((value) => !value)}
        >
          Zeit nachtragen
        </Button>
      </div>
      <TimeSection className="sm:px-5 sm:py-4">
        <div className="mb-2 flex items-center justify-between gap-2 text-meta">
          <h2 className="font-semibold">Wochensumme</h2>
          <span className="font-mono text-text-2">
            {duration(grid?.totalSeconds)}
            {capacity ? ` / ${duration(capacity)} Std.` : " Std."}
          </span>
        </div>
        <CapacityBar seconds={grid?.totalSeconds ?? 0} capacity={capacity} />
      </TimeSection>
      <FavouritesStrip />
      <BulkEditSection week={week} />
      <DaySuggestions week={week} today={today} />
      {adding && (
        <TimeSection title="Zeit nachtragen">
          <EntryForm
            seed={{ date: today >= week && today <= end ? today : week }}
            onDone={() => setAdding(false)}
            onCancel={() => setAdding(false)}
          />
        </TimeSection>
      )}
      {result.isError && <FieldMessage>{errorText(result.error)}</FieldMessage>}
      {result.isPending && <Quiet>Zeit wird geladen …</Quiet>}
      {[...byDay]
        .sort(([a], [b]) => b.localeCompare(a))
        .map(([day, entries]) => (
          <TimeSection
            key={day}
            title={
              day === today
                ? `Heute · ${dayLabel(day, true)}`
                : dayLabel(day, true)
            }
            action={
              <span className="font-mono text-meta text-text-2">
                {duration(
                  grid?.dayTotals[grid.days.indexOf(day)] ??
                    entries.reduce((sum, item) => sum + item.seconds, 0),
                )}{" "}
                Std.
              </span>
            }
          >
            {entries.length ? (
              <div className="divide-y divide-line">
                {entries.map((entry) => (
                  <EntryLine
                    key={entry.id}
                    entry={entry}
                    findings={audit?.findings.filter((finding) =>
                      finding.entries.includes(entry.id),
                    )}
                    lock={freezeReason(
                      entry,
                      config,
                      zone,
                      grid?.state === "approved" ? [week] : [],
                    )}
                    onOptimisticDelete={() => optimisticDelete(entry.id)}
                    onEditChange={(open) => {
                      setEditing((current) => {
                        const next = new Map(current);
                        if (open) next.set(entry.id, { day, entry });
                        else next.delete(entry.id);
                        return next;
                      });
                    }}
                  />
                ))}
              </div>
            ) : (
              <Quiet>Für heute ist noch keine Zeit erfasst.</Quiet>
            )}
          </TimeSection>
        ))}
      {!result.isPending && !byDay.size && (
        <TimeSection>
          <Quiet>In dieser Woche ist keine Zeit erfasst.</Quiet>
        </TimeSection>
      )}
      <AbsencesPanel today={today} />
    </div>
  );
}

export function EntryLine({
  entry,
  findings = [],
  lock,
  onOptimisticDelete,
  onEditChange,
  clip,
  canEdit = true,
}: {
  entry: Entry;
  findings?: Finding[];
  lock?: { label: string | null; frozen: boolean };
  onOptimisticDelete?: () => () => void;
  onEditChange?: (open: boolean) => void;
  canEdit?: boolean;
  clip?: { start: number; end: number };
}) {
  const [edit, setEdit] = useState(false);
  const changeEdit = (open: boolean) => {
    setEdit(open);
    onEditChange?.(open);
  };
  const [split, setSplit] = useState(false);
  const timer = useTimer();
  const openTask = useOpenTask();
  const { zone } = useTimeSettings();
  const { write } = useTimeWrite();
  const editable = canEdit && !lock?.frozen;
  const warnings = findings
    .filter((item) => item.severity !== "info" || item.kind === "agent_written")
    .slice(0, 3);
  const project = entry.project?.name ?? "Ohne Projekt";
  const displayStart = clip
    ? new Date(Math.max(clip.start, Date.parse(entry.startedAt))).toISOString()
    : entry.startedAt;
  const displayEnd =
    clip && entry.endedAt
      ? new Date(Math.min(clip.end, Date.parse(entry.endedAt))).toISOString()
      : entry.endedAt;
  const displaySeconds =
    clip && displayEnd
      ? Math.max(
          0,
          Math.floor(
            (Date.parse(displayEnd) - Date.parse(displayStart)) / 1000,
          ),
        )
      : entry.seconds;
  const label = entryLabel(entry);
  return (
    <article id={`entry-${entry.id}`} className="py-2.5">
      {edit ? (
        <EntryForm
          entry={entry}
          onDone={() => changeEdit(false)}
          onCancel={() => changeEdit(false)}
        />
      ) : (
        <div className="grid grid-cols-[minmax(0,1fr)_auto] items-start gap-x-3 gap-y-1">
          <div className="min-w-0">
            {editable ? (
              <button
                type="button"
                className="block max-w-full truncate text-left text-title font-medium hover-fine:text-strom"
                title="Eintrag bearbeiten"
                onClick={() => changeEdit(true)}
              >
                {label}
              </button>
            ) : (
              <p className="truncate text-title font-medium">{label}</p>
            )}
            <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-meta text-text-2">
              {label !== project && (
                <span className="inline-flex items-center gap-1.5">
                  <Bead />
                  {project}
                </span>
              )}
              {entry.task && (
                <button
                  type="button"
                  onClick={() => openTask(entry.task?.num ?? 0)}
                  className="font-mono text-[12px] text-strom"
                >
                  Z-{entry.task.num}
                </button>
              )}
              <span className="font-mono text-[12px]">
                {clockTime(displayStart, zone)}–
                {displayEnd ? clockTime(displayEnd, zone) : "läuft"}
              </span>
              {entry.billable && (
                <span className="text-text-3">Abrechenbar</span>
              )}
            </div>
          </div>
          <div className="flex items-center gap-1">
            <span className="font-mono text-meta tabular-nums text-text">
              {entry.endedAt ? duration(displaySeconds) : "Läuft"}
            </span>
            <Menu
              label="Eintragaktionen"
              trigger={
                <Button
                  size="sm"
                  square
                  variant="ghost"
                  aria-label="Eintragaktionen"
                  icon={<IconMore size={16} />}
                />
              }
              items={[
                {
                  label: "Timer fortsetzen",
                  icon: <IconPlay size={14} />,
                  disabled: !entry.endedAt,
                  onSelect: () => timer?.continueEntry(entry.id),
                },
                {
                  label: "Bearbeiten",
                  disabled: !editable,
                  onSelect: () => changeEdit(true),
                },
                {
                  label: "Teilen",
                  disabled: !editable || !entry.endedAt,
                  onSelect: () => setSplit(true),
                },
                {
                  label: "An anderen Tag kopieren",
                  disabled: !entry.endedAt,
                  onSelect: () =>
                    timer?.log({
                      date: localDate(new Date(), zone),
                      project: entry.project?.slug,
                      task: entry.task?.num,
                      taskTitle: entry.task?.title,
                      description: entry.description,
                      billable: entry.billable,
                      duration: duration(entry.seconds, true),
                    }),
                },
                {
                  label: "Löschen",
                  disabled: !editable,
                  onSelect: () => {
                    void write(
                      "time.delete",
                      { id: entry.id },
                      "Zeit gelöscht",
                      onOptimisticDelete,
                    ).catch((error) => toast.error(errorText(error)));
                  },
                },
              ]}
            />
          </div>
          {(lock?.label || warnings.length > 0) && (
            <div className="col-span-2 flex flex-wrap gap-x-3 gap-y-1 text-meta">
              {lock?.label && <span className="text-text-3">{lock.label}</span>}
              {warnings.map((item) => (
                <span
                  className={
                    item.kind === "agent_written"
                      ? "text-text-3"
                      : "text-bernstein"
                  }
                  key={`${item.kind}-${item.entries.join("-")}`}
                >
                  {findingText(item)}
                </span>
              ))}
            </div>
          )}
        </div>
      )}
      <Dialog open={split} onOpenChange={setSplit} title="Zeiteintrag teilen">
        {split && <Split entry={entry} close={() => setSplit(false)} />}
      </Dialog>
    </article>
  );
}

export function Split({ entry, close }: { entry: Entry; close: () => void }) {
  const { zone } = useTimeSettings();
  const [at, setAt] = useState(() =>
    localInput(
      new Date(
        (Date.parse(entry.startedAt) +
          Date.parse(entry.endedAt ?? entry.startedAt)) /
          2,
      ).toISOString(),
      zone,
    ),
  );
  const [message, setMessage] = useState("");
  const id = useId();
  const { write, busy } = useTimeWrite();
  return (
    <form
      className="space-y-3 p-5"
      onSubmit={(event) => {
        event.preventDefault();
        void (async () => {
          try {
            await write(
              "time.split",
              { id: entry.id, at: dateTime(at, zone) },
              "Zeit geteilt",
            );
            close();
          } catch (error) {
            setMessage(errorText(error));
          }
        })();
      }}
    >
      <label htmlFor={id} className="time-field">
        Teilen um{" "}
        <Input
          id={id}
          required
          type="datetime-local"
          value={at}
          onChange={(event) => setAt(event.target.value)}
        />
      </label>
      <FieldMessage>{message}</FieldMessage>
      <Button type="submit" variant="primary" disabled={busy}>
        Eintrag teilen
      </Button>
    </form>
  );
}
