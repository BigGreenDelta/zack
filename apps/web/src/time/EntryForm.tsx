import type { OpInput } from "@zack/core";
import { type FormEvent, useId, useState } from "react";
import { errorText } from "../lib/api";
import { useProjects } from "../shell/data";
import { Button } from "../ui/Button";
import { FieldMessage, field, Input } from "../ui/Input";
import { useTimeSettings, useTimeWrite } from "./actions";
import {
  dateTime,
  durationInput,
  type Entry,
  localDate,
  localInput,
  plusDays,
} from "./model";
import { type Choice, TaskChoice } from "./TaskChoice";

export type EntrySeed = {
  project?: string;
  task?: number;
  taskTitle?: string;
  date?: string;
  start?: string;
  end?: string;
  description?: string;
  actor?: string;
  billable?: boolean;
};

export function EntryForm({
  seed,
  entry,
  onDone,
  onCancel,
  onOptimistic,
}: {
  seed?: EntrySeed;
  entry?: Entry;
  onDone: () => void;
  onCancel?: () => void;
  onOptimistic?: (values: Partial<Entry>) => () => void;
}) {
  const { config, zone } = useTimeSettings();
  const projects = useProjects();
  const id = useId();
  const initialDay = entry
    ? localDate(entry.startedAt, zone)
    : (seed?.date ?? localDate(new Date(), zone));
  const [day, setDay] = useState(initialDay);
  const [mode, setMode] = useState<"duration" | "interval">(
    entry || seed?.start ? "interval" : "duration",
  );
  const [start, setStart] = useState(
    entry
      ? localInput(entry.startedAt, zone)
      : (seed?.start ?? `${initialDay}T09:00`),
  );
  const [end, setEnd] = useState(
    entry?.endedAt
      ? localInput(entry.endedAt, zone)
      : (seed?.end ?? `${initialDay}T10:00`),
  );
  const [length, setLength] = useState("");
  const [project, setProject] = useState(
    entry?.project?.slug ?? seed?.project ?? "",
  );
  const [task, setTask] = useState<Choice | undefined>(() => {
    const num = entry?.task?.num ?? seed?.task;
    return num
      ? {
          task: num,
          project: entry?.project?.slug ?? seed?.project,
          label: entry?.task?.title ?? seed?.taskTitle ?? `Z-${num}`,
        }
      : undefined;
  });
  const [description, setDescription] = useState(
    entry?.description ?? seed?.description ?? "",
  );
  const [billable, setBillable] = useState<boolean | undefined>(
    entry?.billable ?? seed?.billable,
  );
  const [message, setMessage] = useState("");
  const { write, busy } = useTimeWrite();
  const effectiveBillable =
    billable ?? projects.bySlug.get(project)?.billable ?? false;
  const running = Boolean(entry && !entry.endedAt);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setMessage("");
    try {
      const timing: Pick<
        OpInput<"time.add">,
        "start" | "end" | "date" | "duration"
      > = mode === "interval"
        ? {
            start:
              entry && start === localInput(entry.startedAt, zone)
                ? entry.startedAt
                : dateTime(start, zone),
            ...(!running
              ? {
                  end:
                    entry?.endedAt && end === localInput(entry.endedAt, zone)
                      ? entry.endedAt
                      : dateTime(end, zone),
                }
              : {}),
          }
        : { date: day, duration: durationInput(length) };
      if (
        timing.start &&
        timing.end &&
        Date.parse(timing.end) <= Date.parse(timing.start)
      )
        throw new Error("Das Ende muss nach dem Start liegen.");
      const fields = {
        project: project || null,
        task: task?.task ?? null,
        description,
        billable: effectiveBillable,
      };
      if (entry) {
        const { start, end } = timing;
        const patch = onOptimistic
          ? () =>
              onOptimistic({
                description,
                billable: effectiveBillable,
                ...(start ? { startedAt: start } : {}),
                ...(end ? { endedAt: end } : {}),
                ...(start && end
                  ? {
                      seconds: Math.floor(
                        (Date.parse(end) - Date.parse(start)) / 1000,
                      ),
                    }
                  : {}),
              })
          : undefined;
        await write(
          "time.update",
          {
            id: entry.id,
            ...fields,
            ...(start !== entry.startedAt ? { start } : {}),
            ...(end && end !== entry.endedAt ? { end } : {}),
          },
          "Zeit geändert",
          patch,
        );
      } else {
        const input: OpInput<"time.add"> = {
          ...fields,
          ...timing,
          actor: seed?.actor,
        };
        await write("time.add", input, "Zeit erfasst");
      }
      onDone();
    } catch (error) {
      setMessage(errorText(error));
    }
  }
  return (
    <form className="space-y-3.5" onSubmit={(event) => void submit(event)}>
      {!entry && (
        <div className="flex gap-1" role="group" aria-label="Erfassungsart">
          <Button
            size="sm"
            variant={mode === "duration" ? "secondary" : "ghost"}
            onClick={() => setMode("duration")}
          >
            Dauer
          </Button>
          <Button
            size="sm"
            variant={mode === "interval" ? "secondary" : "ghost"}
            onClick={() => setMode("interval")}
          >
            Von–bis
          </Button>
        </div>
      )}
      <div className="grid grid-cols-2 gap-3 max-[420px]:grid-cols-1">
        {mode === "duration" ? (
          <>
            <label className="time-field" htmlFor={`${id}-date`}>
              Datum
              <Input
                id={`${id}-date`}
                type="date"
                required
                value={day}
                onChange={(event) => setDay(event.target.value)}
              />
            </label>
            <label className="time-field" htmlFor={`${id}-duration`}>
              Dauer
              <Input
                id={`${id}-duration`}
                required
                placeholder="1:30 oder 90m"
                value={length}
                onChange={(event) => setLength(event.target.value)}
              />
            </label>
          </>
        ) : (
          <>
            <label className="time-field" htmlFor={`${id}-start`}>
              Von
              <Input
                id={`${id}-start`}
                type="datetime-local"
                required
                value={start}
                onChange={(event) => {
                  const value = event.target.value;
                  setStart(value);
                  if (!entry && value >= end)
                    setEnd(`${plusDays(value.slice(0, 10), 0)}T23:59`);
                }}
              />
            </label>
            {!running && (
              <label className="time-field" htmlFor={`${id}-end`}>
                Bis
                <Input
                  id={`${id}-end`}
                  type="datetime-local"
                  required
                  value={end}
                  onChange={(event) => setEnd(event.target.value)}
                />
              </label>
            )}
          </>
        )}
        <label className="time-field">
          Projekt
          <select
            className={`${field} h-11`}
            required={config?.requireProject}
            value={project}
            onChange={(event) => {
              setProject(event.target.value);
              setTask(undefined);
              setBillable(undefined);
            }}
          >
            <option value="">Projekt wählen</option>
            {entry?.project && !projects.bySlug.has(entry.project.slug) && (
              <option value={entry.project.slug}>{entry.project.name}</option>
            )}
            {projects.list.map((item) => (
              <option key={item.id} value={item.slug}>
                {item.name}
              </option>
            ))}
          </select>
        </label>
        <div className="time-field">
          <span>Aufgabe</span>
          <TaskChoice
            value={task}
            project={project || undefined}
            label="Aufgabe suchen"
            onChange={(choice) => {
              setTask(choice);
              if (choice?.project && choice.project !== project) {
                setProject(choice.project);
                setBillable(undefined);
              }
            }}
          />
        </div>
      </div>
      <label className="time-field" htmlFor={`${id}-description`}>
        Beschreibung
        <Input
          id={`${id}-description`}
          value={description}
          placeholder="Was hast du gemacht?"
          required={config?.requireDescription && !running}
          maxLength={600}
          onChange={(event) => setDescription(event.target.value)}
        />
      </label>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <label className="time-toggle">
          <input
            type="checkbox"
            checked={effectiveBillable}
            onChange={(event) => setBillable(event.target.checked)}
          />{" "}
          Abrechenbar
        </label>
        <div className="flex flex-wrap gap-1">
          {onCancel && (
            <Button variant="ghost" onClick={onCancel}>
              Abbrechen
            </Button>
          )}
          <Button type="submit" variant="primary" disabled={busy}>
            {entry ? "Speichern" : "Zeit erfassen"}
          </Button>
        </div>
      </div>
      <FieldMessage>{message}</FieldMessage>
    </form>
  );
}
