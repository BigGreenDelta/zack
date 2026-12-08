import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpInput } from "@zack/core";
import { useId, useRef, useState } from "react";
import { errorText, opQuery } from "../lib/api";
import { useMe, useProjects } from "../shell/data";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, field, Input } from "../ui/Input";
import { IconCopy, IconPlus } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { useTimeSettings, useTimeWrite } from "./actions";
import {
  dayLabel,
  duration,
  durationInput,
  gridMove,
  monday,
  plusDays,
  previewDuration,
  type Timesheet,
  weekLabels,
  weekNumber,
} from "./model";
import { type Choice, TaskChoice } from "./TaskChoice";
import { CapacityBar, PeriodNav, Quiet, TimeSection } from "./ui";

const names = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
type Row = Timesheet["rows"][number];
const rowKey = (row: Row) =>
  `${row.projectId ?? "none"}:${row.taskId ?? "none"}`;

export function WeekView({
  week,
  setWeek,
  today,
  actor,
}: {
  week: string;
  setWeek: (week: string) => void;
  today: string;
  actor?: string;
}) {
  return (
    <div className="space-y-4">
      <PeriodNav
        label={`KW ${weekNumber(week)} · ${dayLabel(week)} – ${dayLabel(plusDays(week, 6))}`}
        onBack={() => setWeek(plusDays(week, -7))}
        onNext={() => setWeek(plusDays(week, 7))}
        onToday={
          week !== monday(today) ? () => setWeek(monday(today)) : undefined
        }
        todayLabel="Aktuelle Woche"
      />
      <WeekGrid key={week} week={week} today={today} actor={actor} />
    </div>
  );
}

export function WeekGrid({
  week,
  actor,
  today,
  review = false,
}: {
  week: string;
  actor?: string;
  today: string;
  review?: boolean;
}) {
  const me = useMe();
  const projects = useProjects();
  const { config } = useTimeSettings();
  const query = opQuery("time.week", { week, actor });
  const result = useQuery(query);
  const client = useQueryClient();
  const data = result.data;
  const [extras, setExtras] = useState<Row[]>([]);
  const [adding, setAdding] = useState(false);
  const [editors, setEditors] = useState<Set<string>>(() => new Set());
  const { write, busy } = useTimeWrite();
  const table = useRef<HTMLTableElement>(null);
  if (result.isError)
    return <FieldMessage>{errorText(result.error)}</FieldMessage>;
  if (!data) return <Quiet>Woche wird geladen …</Quiet>;
  const rows = [
    ...data.rows,
    ...extras.filter(
      (row) =>
        !data.rows.some(
          (item) =>
            item.project?.slug === row.project?.slug &&
            item.task?.num === row.task?.num,
        ),
    ),
  ];
  const capacity = data.capacitySeconds.reduce((sum, item) => sum + item, 0);
  const owner = me.role === "owner";
  const mayEdit =
    !review &&
    (!actor || actor === me.handle || owner) &&
    data.state !== "approved";
  const run = (withTime: boolean) => {
    void write(
      "time.copy_week",
      { from: plusDays(week, -7), to: week, withTime },
      "Woche übernommen",
    ).catch((error) => toast.error(errorText(error)));
  };
  return (
    <div className="space-y-4">
      <TimeSection
        title={
          review ? `Stundenzettel · KW ${weekNumber(week)}` : "Stundenzettel"
        }
        action={
          <span
            className={`rounded-full bg-fill-2 px-2.5 py-1 text-meta ${data.state === "approved" ? "text-minze" : data.state === "rejected" ? "text-bernstein" : "text-text-2"}`}
          >
            {weekLabels[data.state]}
          </span>
        }
      >
        {data.approval?.note && (
          <p className="mb-3 text-meta text-bernstein">{data.approval.note}</p>
        )}
        <div className="-mx-4 overflow-x-auto sm:-mx-5">
          <table
            ref={table}
            className="time-grid w-full min-w-[644px] border-collapse text-meta"
          >
            <thead>
              <tr className="text-text-2">
                <th scope="col" className="time-grid-label text-left">
                  Projekt / Aufgabe
                </th>
                {data.days.map((day, i) => (
                  <th
                    scope="col"
                    key={day}
                    className={`px-1 py-2 text-center font-medium ${day === today ? "text-strom" : ""}`}
                  >
                    {names[i]}{" "}
                    <span className="block font-mono text-[11px] text-text-3">
                      {day.slice(8, 10)}.{day.slice(5, 7)}.
                    </span>
                  </th>
                ))}
                <th scope="col" className="px-3 text-right font-medium">
                  Summe
                </th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row, i) => (
                <tr key={rowKey(row)} className="border-t border-line">
                  <th
                    scope="row"
                    className="time-grid-label text-left font-medium"
                  >
                    <span className="flex items-center gap-1.5">
                      <Bead
                        hue={
                          row.project
                            ? projects.hue(row.project.slug)
                            : undefined
                        }
                      />
                      <span className="truncate">
                        {row.project?.name ?? "Ohne Projekt"}
                      </span>
                    </span>
                    {row.task && (
                      <span className="mt-0.5 block truncate text-[12px] font-normal text-text-3">
                        {row.task.title}
                      </span>
                    )}
                  </th>
                  {data.days.map((day, col) => {
                    const key = `${rowKey(row)}:${day}`;
                    const locked =
                      config?.lockedUntil && day <= config.lockedUntil
                        ? "Zum Bearbeiten das Sperrdatum ändern."
                        : data.state === "approved"
                          ? "Zum Bearbeiten die Woche wieder öffnen."
                          : undefined;
                    const unavailable =
                      !mayEdit || Boolean(locked) || day > today;
                    const cellLabel = `${row.task?.title ?? row.project?.name ?? "Ohne Projekt"} · ${dayLabel(day, true)}`;
                    return (
                      <td
                        key={day}
                        className={`min-w-[58px] p-0.5 text-center ${col > 4 ? "bg-fill-1" : ""}`}
                      >
                        {editors.has(key) ? (
                          <CellEditor
                            initial={row.seconds[col]}
                            label={cellLabel}
                            close={(restoreFocus) => {
                              setEditors((current) => {
                                const next = new Set(current);
                                next.delete(key);
                                return next;
                              });
                              if (restoreFocus)
                                requestAnimationFrame(() => {
                                  if (document.activeElement === document.body)
                                    table.current
                                      ?.querySelector<HTMLButtonElement>(
                                        `[data-cell="${i}:${col}"]`,
                                      )
                                      ?.focus();
                                });
                            }}
                            onSaved={(seconds) =>
                              client.setQueryData(query.queryKey, (current) => {
                                if (!current) return current;
                                const existing = current.rows.find(
                                  (item) =>
                                    item.projectId === row.projectId &&
                                    item.task?.num === row.task?.num,
                                );
                                const previous = existing?.seconds[col] ?? 0;
                                const delta = seconds - previous;
                                if (!delta) return current;
                                const updated = {
                                  ...(existing ?? row),
                                  seconds: current.days.map((_, index) =>
                                    index === col
                                      ? seconds
                                      : (existing?.seconds[index] ?? 0),
                                  ),
                                };
                                return {
                                  ...current,
                                  rows: existing
                                    ? current.rows.map((item) =>
                                        item === existing ? updated : item,
                                      )
                                    : [...current.rows, updated],
                                  dayTotals: current.dayTotals.map(
                                    (total, index) =>
                                      index === col ? total + delta : total,
                                  ),
                                  totalSeconds: current.totalSeconds + delta,
                                };
                              })
                            }
                            cell={{
                              actor,
                              date: day,
                              project: row.project?.slug ?? null,
                              task: row.task?.num,
                              defaultDescription: config?.requireDescription
                                ? (row.task?.title ??
                                  row.project?.name ??
                                  "Stundenzettel")
                                : undefined,
                            }}
                          />
                        ) : (
                          <Button
                            size="sm"
                            variant="ghost"
                            aria-label={`${cellLabel}, ${duration(row.seconds[col])}`}
                            title={locked}
                            aria-disabled={unavailable}
                            data-cell={`${i}:${col}`}
                            className={`!h-10 w-full !min-w-0 !px-1 font-mono tabular-nums ${row.seconds[col] ? "!text-text" : "!text-text-3"}`}
                            onClick={() => {
                              if (unavailable) return;
                              setExtras((current) =>
                                current.some(
                                  (item) => rowKey(item) === rowKey(row),
                                )
                                  ? current
                                  : [
                                      ...current,
                                      {
                                        ...row,
                                        seconds: data.days.map(() => 0),
                                      },
                                    ],
                              );
                              setEditors(
                                (current) => new Set([...current, key]),
                              );
                            }}
                            onKeyDown={(event) => {
                              const next = gridMove(
                                i,
                                col,
                                event.key,
                                rows.length,
                              );
                              if (next) {
                                event.preventDefault();
                                table.current
                                  ?.querySelector<HTMLButtonElement>(
                                    `[data-cell="${next.row}:${next.col}"]`,
                                  )
                                  ?.focus();
                              }
                            }}
                          >
                            {row.seconds[col]
                              ? duration(row.seconds[col])
                              : "–"}
                          </Button>
                        )}
                      </td>
                    );
                  })}
                  <td className="px-3 text-right font-mono font-semibold tabular-nums">
                    {duration(
                      row.seconds.reduce((sum, seconds) => sum + seconds, 0),
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
            <tfoot>
              <tr className="border-t border-line bg-fill-1 font-semibold">
                <th scope="row" className="time-grid-label text-left">
                  Gesamt
                </th>
                {data.dayTotals.map((total, index) => (
                  <td
                    key={data.days[index]}
                    className="p-1 text-center font-mono tabular-nums"
                  >
                    {duration(total)}
                  </td>
                ))}
                <td className="px-3 text-right font-mono tabular-nums">
                  {duration(data.totalSeconds)}
                </td>
              </tr>
            </tfoot>
          </table>
        </div>
        {!rows.length && <Quiet>Noch keine Zeiten in dieser Woche.</Quiet>}
        <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
          {mayEdit && (
            <div className="flex flex-wrap items-center gap-1">
              <Button
                size="sm"
                variant="secondary"
                icon={<IconPlus size={14} />}
                onClick={() => setAdding(true)}
              >
                Zeile hinzufügen
              </Button>
              {(!actor || actor === me.handle) && (
                <Menu
                  label="Letzte Woche übernehmen"
                  trigger={
                    <Button
                      size="sm"
                      variant="ghost"
                      icon={<IconCopy size={14} />}
                    >
                      Letzte Woche übernehmen
                    </Button>
                  }
                  items={[
                    { label: "Nur Zeilen", onSelect: () => run(false) },
                    { label: "Zeilen und Zeiten", onSelect: () => run(true) },
                  ]}
                />
              )}
            </div>
          )}
        </div>
      </TimeSection>
      <TimeSection>
        <div className="mb-2 flex items-center justify-between gap-2 text-meta">
          <h2 className="font-semibold">Wochensumme</h2>
          <span className="font-mono text-text-2">
            {duration(data.totalSeconds)} / {duration(capacity)} Std.
          </span>
        </div>
        <CapacityBar seconds={data.totalSeconds} capacity={capacity} />
        {!review &&
          (!actor || actor === me.handle) &&
          (data.state === "open" || data.state === "rejected") && (
            <div className="mt-4 flex flex-wrap items-center justify-between gap-2">
              <p className="text-meta text-text-2">
                Einreichen ist freiwillig. Die Woche erscheint zur Freigabe in
                der Inbox.
              </p>
              <Button
                size="sm"
                variant="primary"
                disabled={busy || week > monday(today)}
                onClick={() => {
                  void write(
                    "time.submit",
                    { week },
                    "Woche eingereicht",
                  ).catch((error) => toast.error(errorText(error)));
                }}
              >
                Woche einreichen
              </Button>
            </div>
          )}
      </TimeSection>
      <Dialog open={adding} onOpenChange={setAdding} title="Zeile hinzufügen">
        {adding && (
          <AddRow
            add={(row) => {
              setExtras((current) =>
                current.some((item) => rowKey(item) === rowKey(row))
                  ? current
                  : [...current, row],
              );
              setAdding(false);
            }}
          />
        )}
      </Dialog>
    </div>
  );
}

function CellEditor({
  initial,
  label,
  close,
  cell,
  onSaved,
}: {
  initial: number;
  label: string;
  close: (restoreFocus: boolean) => void;
  cell: Omit<OpInput<"time.set">, "duration">;
  onSaved: (seconds: number) => void;
}) {
  const [original] = useState(initial ? duration(initial) : "");
  const [value, setValue] = useState(original);
  const [message, setMessage] = useState("");
  const { write, busy } = useTimeWrite();
  const pending = useRef(false);
  const cancelled = useRef(false);
  async function commit(blur: boolean) {
    if (pending.current || cancelled.current) return;
    if (value === original) {
      close(!blur);
      return;
    }
    if (previewDuration(value) === null) {
      setMessage("Gib eine Dauer wie 1:30, 1,5 oder 90m ein.");
      return;
    }
    pending.current = true;
    setMessage("");
    try {
      const saved = await write(
        "time.set",
        { ...cell, duration: durationInput(value || "0") },
        "Stundenzettel geändert",
      );
      if (saved) {
        onSaved(saved.seconds);
        close(!blur);
      }
    } catch (error) {
      setMessage(errorText(error));
      toast.error(errorText(error));
    } finally {
      pending.current = false;
    }
  }
  return (
    <Input
      aria-label={label}
      autoFocus
      onFocus={(event) => event.target.select()}
      value={value}
      readOnly={busy}
      aria-invalid={Boolean(message)}
      title={message || undefined}
      className="!h-10 !px-1 text-center font-mono text-[13px]"
      placeholder="0:00"
      onChange={(event) => setValue(event.target.value)}
      onBlur={() => void commit(true)}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          cancelled.current = true;
          if (!pending.current) close(true);
        }
        if (event.key === "Enter") {
          event.preventDefault();
          void commit(false);
        }
      }}
    />
  );
}

function AddRow({ add }: { add: (row: Row) => void }) {
  const projects = useProjects();
  const id = useId();
  const [slug, setSlug] = useState("");
  const [task, setTask] = useState<Choice>();
  return (
    <form
      className="space-y-4 p-5"
      onSubmit={(event) => {
        event.preventDefault();
        const project = projects.bySlug.get(slug);
        if (!project) return;
        add({
          projectId: project.id,
          project: { id: project.id, slug, name: project.name },
          taskId: task?.task ? `task-${task.task}` : null,
          task: task?.task
            ? { id: `task-${task.task}`, num: task.task, title: task.label }
            : null,
          seconds: Array<number>(7).fill(0),
        });
      }}
    >
      <label htmlFor={id} className="time-field">
        Projekt
        <select
          className={`${field} h-11`}
          id={id}
          value={slug}
          required
          onChange={(event) => {
            setSlug(event.target.value);
            setTask(undefined);
          }}
        >
          <option value="">Projekt wählen</option>
          {projects.list.map((project) => (
            <option key={project.id} value={project.slug}>
              {project.name}
            </option>
          ))}
        </select>
      </label>
      <TaskChoice
        project={slug || undefined}
        value={task}
        label="Aufgabe suchen (optional)"
        onChange={(next) => {
          setTask(next);
          if (next?.project) setSlug(next.project);
        }}
      />
      <Button type="submit" variant="primary">
        Zeile hinzufügen
      </Button>
    </form>
  );
}
