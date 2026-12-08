import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import type { OpInput } from "@zack/core";
import {
  createContext,
  type FormEvent,
  type ReactNode,
  use,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { useShortcut } from "../keyboard/registry";
import { errorText, op, opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import type { TaskCard } from "../tasks/model";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input } from "../ui/Input";
import { IconClock, IconPause } from "../ui/icons";
import { toast } from "../ui/Toast";
import { timerKey, useTimeSettings, useTimeWrite } from "./actions";
import { EntryForm, type EntrySeed } from "./EntryForm";
import { TimeLine } from "./Line";
import {
  clockTime,
  dateTime,
  dayLabel,
  duration,
  type Entry,
  entryLabel,
  freezeReason,
  localDate,
  monday,
  plusDays,
} from "./model";
import { RunawayTimer } from "./RunawayTimer";
import type { Choice } from "./TaskChoice";

type Timer = {
  entry: Entry | null;
  clock: Clock | undefined;
  today: string;
  busy: boolean;
  openStart: () => void;
  stop: () => void;
  start: (
    choice: Choice,
    billable?: boolean,
    description?: string,
  ) => Promise<void>;
  log: (seed?: EntrySeed) => void;
  continueEntry: (id: string) => void;
  /** Start from a ready `time.start` input, e.g. what `time.parse` returned. */
  startInput: (input: OpInput<"time.start">, label?: string) => Promise<void>;
  /** Ask what really happened to a timer that ran too long. */
  ask: () => void;
  keep: (id: string) => void;
  kept: (id: string) => boolean;
};
/** A timer past this many hours is asked about, never stopped silently. */
export const longRunSeconds = 10 * 3600;
const keptKey = "zeit.kept";
function readKept(): string[] {
  try {
    return JSON.parse(localStorage.getItem(keptKey) ?? "[]");
  } catch {
    return [];
  }
}
const TimeContext = createContext<Timer | undefined>(undefined);
export const useTimer = () => use(TimeContext);

type Clock = { server: number; received: number };
const nowFrom = (clock: Clock) =>
  clock.server + performance.now() - clock.received;
type TimerAction = {
  entry: Entry | null;
  start?: OpInput<"time.start">;
  label: string;
};

const clockQueries = new Set([
  "time.active",
  "time.list",
  "time.week",
  "time.report",
  "time.audit",
  "time.overview",
]);

function useTimerStatus(zone: string) {
  const client = useQueryClient();
  const { data, refetch } = useQuery({
    queryKey: timerKey,
    queryFn: async () => {
      const status = await op("time.status", {});
      return {
        entry: status.entry,
        clock: {
          server: Date.parse(status.serverNow),
          received: performance.now(),
        },
      };
    },
  });
  const [day, setDay] = useState<string>();
  const previousDay = useRef<string>(undefined);
  const clock = data?.clock;
  useEffect(() => {
    let alarm: ReturnType<typeof setTimeout>;
    function schedule() {
      if (!clock) return;
      const now = nowFrom(clock);
      const today = localDate(now, zone);
      if (previousDay.current && previousDay.current !== today) {
        void client.invalidateQueries({
          predicate: ({ queryKey: [kind, name] }) =>
            kind === "op" && typeof name === "string" && clockQueries.has(name),
        });
      }
      previousDay.current = today;
      setDay(today);
      const midnight = Date.parse(
        dateTime(`${plusDays(today, 1)}T00:00`, zone, { shiftPastGap: true }),
      );
      alarm = setTimeout(
        () => {
          schedule();
          void refetch();
        },
        Math.max(50, midnight - now + 50),
      );
    }
    function resume() {
      if (document.visibilityState === "visible") {
        clearTimeout(alarm);
        schedule();
        void refetch();
      }
    }
    schedule();
    document.addEventListener("visibilitychange", resume);
    window.addEventListener("pageshow", resume);
    window.addEventListener("focus", resume);
    return () => {
      clearTimeout(alarm);
      document.removeEventListener("visibilitychange", resume);
      window.removeEventListener("pageshow", resume);
      window.removeEventListener("focus", resume);
    };
  }, [client, clock, refetch, zone]);
  return {
    entry: data?.entry ?? null,
    clock,
    today: day ?? localDate(new Date(), zone),
  };
}

export function TimeProvider({ children }: { children: ReactNode }) {
  const [quick, setQuick] = useState(false);
  const [draft, setDraft] = useState<EntrySeed>();
  const [confirm, setConfirm] = useState<TimerAction>();
  const [asking, setAsking] = useState(false);
  const [kept, setKept] = useState<string[]>(() =>
    typeof localStorage === "undefined" ? [] : readKept(),
  );
  const { config, zone } = useTimeSettings();
  const { entry, clock, today } = useTimerStatus(zone);
  const { write, busy } = useTimeWrite();
  const perform = useCallback(
    async (action: TimerAction, text?: string) => {
      if (action.start) {
        await write(
          "time.start",
          {
            ...action.start,
            previousId: action.entry?.id ?? null,
            stopDescription: text,
          },
          action.label,
        );
      } else if (action.entry) {
        await write(
          "time.stop",
          { id: action.entry.id, description: text },
          action.label,
        );
      }
    },
    [write],
  );
  const request = useCallback(
    async (action: TimerAction) => {
      if (action.entry) {
        const lock = freezeReason(action.entry, config, zone);
        if (lock.frozen) {
          toast.error(lock.label ?? "Dieser Timer ist gesperrt.");
          return;
        }
      }
      if (
        action.entry &&
        config?.requireDescription &&
        !action.entry.description.trim()
      )
        setConfirm(action);
      else await perform(action);
    },
    [config, perform, zone],
  );
  const start = useCallback(
    (choice: Choice, billable?: boolean, description?: string) =>
      request({
        entry,
        start: {
          task: choice.task,
          project: choice.task ? undefined : choice.project,
          billable,
          description,
        },
        label: entry ? "Timer gewechselt" : "Timer gestartet",
      }),
    [entry, request],
  );
  const overdue = useCallback(
    () =>
      Boolean(
        entry &&
          clock &&
          !kept.includes(entry.id) &&
          (nowFrom(clock) - Date.parse(entry.startedAt)) / 1000 >
            longRunSeconds,
      ),
    [entry, clock, kept],
  );
  const stop = useCallback(() => {
    if (!entry) return;
    if (overdue()) return setAsking(true);
    void request({ entry, label: "Timer gestoppt" }).catch((error) =>
      toast.error(errorText(error)),
    );
  }, [entry, request, overdue]);
  const startInput = useCallback(
    (input: OpInput<"time.start">, label?: string) =>
      request({
        entry,
        start: input,
        label: label ?? (entry ? "Timer gewechselt" : "Timer gestartet"),
      }),
    [entry, request],
  );
  const keep = useCallback((id: string) => {
    setKept((current) => {
      const next = [...current.filter((item) => item !== id), id].slice(-20);
      try {
        localStorage.setItem(keptKey, JSON.stringify(next));
      } catch {}
      return next;
    });
  }, []);
  const isKept = useCallback((id: string) => kept.includes(id), [kept]);
  const ask = useCallback(() => setAsking(true), []);
  const continueEntry = useCallback(
    (id: string) => {
      void request({
        entry,
        start: { from: id },
        label: "Timer fortgesetzt",
      }).catch((error) => toast.error(errorText(error)));
    },
    [entry, request],
  );
  const openStart = useCallback(() => setQuick(true), []);
  const log = useCallback((seed?: EntrySeed) => setDraft(seed ?? {}), []);
  const state = useMemo(
    () => ({
      entry,
      clock,
      today,
      busy,
      start,
      stop,
      openStart,
      log,
      continueEntry,
      startInput,
      ask,
      keep,
      kept: isKept,
    }),
    [
      entry,
      clock,
      today,
      busy,
      start,
      stop,
      openStart,
      log,
      continueEntry,
      startInput,
      ask,
      keep,
      isKept,
    ],
  );
  return (
    <TimeContext.Provider value={state}>
      {children}
      <TimerShortcut />
      <RunawayTimer />
      {entry && clock && (
        <RunningTitle startedAt={entry.startedAt} clock={clock} />
      )}
      <Dialog
        open={quick}
        onOpenChange={setQuick}
        title="Woran arbeitest du?"
        placement="top"
        className="overflow-visible"
      >
        {quick && (
          <div className="p-4 pt-3">
            <TimeLine autoFocus onDone={() => setQuick(false)} />
          </div>
        )}
      </Dialog>
      <Dialog
        open={asking && Boolean(entry)}
        onOpenChange={setAsking}
        title="Was ist passiert?"
        placement="top"
      >
        {asking && entry && (
          <RunAway entry={entry} onDone={() => setAsking(false)} />
        )}
      </Dialog>
      <Dialog
        open={Boolean(confirm)}
        onOpenChange={(open) => {
          if (!open && !busy) setConfirm(undefined);
        }}
        title={confirm?.start ? "Timer wechseln" : "Timer stoppen"}
      >
        {confirm?.entry && (
          <StopDescription
            entry={confirm.entry}
            switching={Boolean(confirm.start)}
            busy={busy}
            confirm={async (text) => {
              await perform(confirm, text);
              setConfirm(undefined);
            }}
          />
        )}
      </Dialog>
      <Dialog
        open={Boolean(draft)}
        onOpenChange={(open) => {
          if (!open) setDraft(undefined);
        }}
        title="Zeit nachtragen"
        className="max-h-[min(88vh,720px)] overflow-y-auto"
      >
        {draft && (
          <div className="p-5">
            <EntryForm
              seed={draft}
              onDone={() => setDraft(undefined)}
              onCancel={() => setDraft(undefined)}
            />
          </div>
        )}
      </Dialog>
    </TimeContext.Provider>
  );
}

function StopDescription({
  entry,
  switching,
  busy,
  confirm,
}: {
  entry: Entry;
  switching: boolean;
  busy: boolean;
  confirm: (text: string) => Promise<void>;
}) {
  const id = useId();
  const [description, setDescription] = useState("");
  const [message, setMessage] = useState("");
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!description.trim()) return setMessage("Gib eine Beschreibung ein.");
    setMessage("");
    try {
      await confirm(description.trim());
    } catch (error) {
      setMessage(errorText(error));
    }
  }
  return (
    <form className="space-y-3 p-5" onSubmit={(event) => void submit(event)}>
      <label className="time-field" htmlFor={id}>
        Beschreibung für {entryLabel(entry)}
        <Input
          id={id}
          autoFocus
          required
          maxLength={600}
          value={description}
          onChange={(event) => setDescription(event.target.value)}
        />
      </label>
      <FieldMessage>{message}</FieldMessage>
      <Button type="submit" variant="primary" disabled={busy}>
        {switching ? "Timer wechseln" : "Timer stoppen"}
      </Button>
    </form>
  );
}

function TimerShortcut() {
  const timer = useTimer();
  useShortcut(
    "time.toggle",
    () => {
      if (timer?.entry) timer.stop();
      else timer?.openStart();
    },
    { scope: ["app", "panel"] },
  );
  return null;
}

export function LiveDigits({
  startedAt,
  clock,
}: {
  startedAt: string;
  clock: Clock;
}) {
  const [now, setNow] = useState<number>();
  useEffect(() => {
    const tick = () => setNow(nowFrom(clock));
    tick();
    const id = setInterval(tick, 1000);
    return () => clearInterval(id);
  }, [clock]);
  return (
    <span className="font-mono tabular-nums">
      <span className="sr-only">Laufende Zeit </span>
      {now ? duration((now - Date.parse(startedAt)) / 1000, true) : "0:00:00"}
    </span>
  );
}

function RunningTitle({
  startedAt,
  clock,
}: {
  startedAt: string;
  clock: Clock;
}) {
  useEffect(() => {
    const original = () => document.title.replace(/^\d+:\d\d:\d\d · /, "");
    const tick = () => {
      document.title = `${duration((nowFrom(clock) - Date.parse(startedAt)) / 1000, true)} · ${original()}`;
    };
    tick();
    const id = setInterval(tick, 1000);
    return () => {
      clearInterval(id);
      document.title = original();
    };
  }, [startedAt, clock]);
  return null;
}

export function ShellTimer({
  mobile,
  collapsed,
  onStart,
}: {
  mobile?: boolean;
  collapsed?: boolean;
  onStart?: () => void;
}) {
  const timer = useTimer();
  const openTask = useOpenTask();
  const run = useRunSeconds(timer?.entry ?? null, timer?.clock);
  if (!timer) return null;
  const { entry } = timer;
  if (!entry) {
    if (mobile) return null;
    return (
      <Button
        variant="ghost"
        shortcut={collapsed ? undefined : "time.toggle"}
        square={collapsed}
        className={collapsed ? "" : "w-full !justify-start"}
        icon={<IconClock size={17} />}
        aria-label="Timer starten"
        onClick={() => {
          onStart?.();
          timer.openStart();
        }}
      >
        {!collapsed && "Timer starten"}
      </Button>
    );
  }
  const label = entry.task?.title ?? entry.project?.name ?? "Timer läuft";
  const overdue = !timer.kept(entry.id) && run > longRunSeconds;
  if (collapsed)
    return (
      <Button
        square
        variant="secondary"
        title={label}
        aria-label="Timer stoppen"
        icon={<IconPause size={15} />}
        onClick={timer.stop}
      />
    );
  return (
    <div
      className={
        mobile
          ? "glass-float rim fixed inset-x-3 z-20 flex h-11 items-center gap-2 rounded-full px-3 md:hidden [bottom:calc(var(--dock)-6px)]"
          : "glass-tile flex min-h-11 items-center gap-2 rounded-card px-2.5"
      }
    >
      {overdue ? (
        <button
          type="button"
          onClick={timer.ask}
          className="size-2 shrink-0 rounded-full bg-glut"
          aria-label="Timer läuft zu lange: fragen, was passiert ist"
          title="Läuft zu lange"
        />
      ) : (
        <span className="size-1.5 shrink-0 rounded-full bg-strom" />
      )}
      <span className="shrink-0 text-[12px] font-semibold text-strom">
        {timer.clock && (
          <LiveDigits
            key={entry.startedAt}
            startedAt={entry.startedAt}
            clock={timer.clock}
          />
        )}
      </span>
      {entry.task ? (
        <button
          type="button"
          className="min-w-0 flex-1 truncate text-left text-[12px] text-text-2"
          onClick={() => openTask(entry.task?.num ?? 0)}
          title={label}
        >
          {label}
        </button>
      ) : (
        <Link
          to="/zeit"
          className="min-w-0 flex-1 truncate text-[12px] text-text-2"
          title={label}
        >
          {label}
        </Link>
      )}
      <Button
        size="sm"
        square
        variant="ghost"
        aria-label="Timer stoppen"
        title="Timer stoppen"
        icon={<IconPause size={15} />}
        disabled={timer.busy}
        onClick={timer.stop}
      />
    </div>
  );
}

export function TaskTimerButton({
  task,
  compact,
}: {
  task: Pick<TaskCard, "num" | "title" | "project" | "status">;
  compact?: boolean;
}) {
  const timer = useTimer();
  if (!timer) return null;
  const mine = timer.entry?.task?.num === task.num;
  if (
    !mine &&
    (!task.project ||
      task.status === "draft" ||
      task.status === "trash" ||
      task.status === "done")
  )
    return null;
  const label = mine ? "Timer stoppen" : "Timer starten";
  return (
    <Button
      type="button"
      size="sm"
      square={compact}
      variant={mine ? "secondary" : "ghost"}
      title={label}
      aria-label={label}
      icon={mine ? <IconPause size={15} /> : <IconClock size={15} />}
      disabled={timer.busy}
      onClick={() => {
        if (mine) timer.stop();
        else
          void timer
            .start({ task: task.num, label: task.title })
            .catch((error) => toast.error(errorText(error)));
      }}
    >
      {!compact && label}
    </Button>
  );
}

export function PersonTimer({ handle }: { handle: string }) {
  const entry = useQuery(opQuery("time.active", {})).data?.find(
    (row) => row.person.handle === handle,
  );
  const openTask = useOpenTask();
  const { zone } = useTimeSettings();
  if (!entry) return null;
  return (
    <div className="flex items-center justify-between gap-2 rounded-card bg-strom/10 px-3 py-2 text-meta">
      <span className="flex min-w-0 items-center gap-2 text-strom">
        <IconClock size={14} />
        {entry.task ? (
          <button
            type="button"
            className="truncate text-left"
            onClick={() => openTask(entry.task?.num ?? 0)}
          >
            {entry.task.title}
          </button>
        ) : (
          <span className="truncate">
            {entry.project?.name ?? "Timer läuft"}
          </span>
        )}
      </span>
      <span className="shrink-0 text-text-2">
        seit {clockTime(entry.startedAt, zone)}
      </span>
    </div>
  );
}

export function TodayTime() {
  const me = useMe();
  const { zone } = useTimeSettings();
  const day = useTimer()?.today ?? localDate(new Date(), zone);
  const data = useQuery(
    opQuery("time.week", { actor: me.handle, week: monday(day) }),
  ).data;
  if (!data) return null;
  const i = data.days.indexOf(day);
  const seconds = data.dayTotals[i] ?? 0;
  const capacity = data.capacitySeconds[i] ?? 0;
  return (
    <Link
      to="/zeit"
      className="flex items-center justify-end gap-2 text-meta text-text-2"
      aria-label="Arbeitszeit heute"
    >
      <IconClock size={14} />
      <span className="font-mono tabular-nums">
        {duration(seconds)}
        {capacity > 0 && ` / ${duration(capacity)}`}
      </span>
    </Link>
  );
}

/** How long a running entry has run, ticking once a minute. */
export function useRunSeconds(entry: Entry | null, clock: Clock | undefined) {
  const [now, setNow] = useState(() => (clock ? nowFrom(clock) : 0));
  useEffect(() => {
    if (!clock) return;
    const tick = () => setNow(nowFrom(clock));
    tick();
    const id = setInterval(tick, 60000);
    return () => clearInterval(id);
  }, [clock]);
  return entry && now ? (now - Date.parse(entry.startedAt)) / 1000 : 0;
}

/**
 * A timer that ran too long is asked about, never silently stopped: end it at
 * the time it really ended, keep it, or throw it away.
 */
export function RunAway({
  entry,
  onDone,
  inline = false,
}: {
  entry: Entry;
  onDone?: () => void;
  inline?: boolean;
}) {
  const timer = useTimer();
  const { zone } = useTimeSettings();
  const { write, busy } = useTimeWrite();
  const id = useId();
  const day = localDate(entry.startedAt, zone);
  const from = clockTime(entry.startedAt, zone);
  const [end, setEnd] = useState(() => {
    if (from < "17:00") return "18:00";
    const later = clockTime(
      new Date(Date.parse(entry.startedAt) + 2 * 3600000).toISOString(),
      zone,
    );
    return later > from ? later : "23:59";
  });
  const [message, setMessage] = useState("");
  const ran = useRunSeconds(entry, timer?.clock);
  const today = timer?.today ?? localDate(new Date(), zone);
  const when =
    day === today
      ? `heute ${from}`
      : day === plusDays(today, -1)
        ? `gestern ${from}`
        : `${dayLabel(day, true)}, ${from}`;
  async function cut() {
    setMessage("");
    try {
      const at = dateTime(
        `${end <= from ? plusDays(day, 1) : day}T${end}`,
        zone,
      );
      await write("time.stop", { id: entry.id, at }, `Timer um ${end} beendet`);
      onDone?.();
    } catch (error) {
      setMessage(errorText(error));
    }
  }
  return (
    <div className={inline ? "space-y-3" : "space-y-4 p-5 pt-3"}>
      <p className="text-body text-text-2">
        <span className="text-text">{entryLabel(entry)}</span> läuft seit {when}{" "}
        · <span className="font-mono tabular-nums">{duration(ran)}</span> Std.
        {inline && " Was ist passiert?"}
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <label htmlFor={id} className="sr-only">
          Ende
        </label>
        <Input
          id={id}
          type="time"
          value={end}
          onChange={(event) => setEnd(event.target.value)}
          className="!h-10 !w-[112px] font-mono"
        />
        <Button
          variant="primary"
          disabled={busy || !end}
          onClick={() => void cut()}
        >
          Um {end || "…"} beenden
        </Button>
        <Button
          variant="ghost"
          disabled={busy}
          onClick={() => {
            timer?.keep(entry.id);
            onDone?.();
          }}
        >
          Läuft wirklich noch
        </Button>
        <Button
          variant="ghost"
          disabled={busy}
          onClick={() => {
            void write("time.delete", { id: entry.id }, "Timer verworfen")
              .then(onDone)
              .catch((error) => setMessage(errorText(error)));
          }}
        >
          Verwerfen
        </Button>
      </div>
      <FieldMessage>{message}</FieldMessage>
    </div>
  );
}
