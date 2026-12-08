import { useQuery } from "@tanstack/react-query";
import type { GermanState } from "@zack/core";
import { type FormEvent, useId, useState } from "react";
import type { InboxItem } from "../inbox/model";
import { errorText, opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { FieldMessage, Input } from "../ui/Input";
import { IconClock, IconPlay } from "../ui/icons";
import { toast } from "../ui/Toast";
import { useTimeSettings, useTimeWrite } from "./actions";
import { ChoiceField } from "./Report";
import { Quiet, TimeSection } from "./ui";

const stateNames: Record<GermanState, string> = {
  BW: "Baden-Württemberg",
  BY: "Bayern",
  BE: "Berlin",
  BB: "Brandenburg",
  HB: "Bremen",
  HH: "Hamburg",
  HE: "Hessen",
  MV: "Mecklenburg-Vorpommern",
  NI: "Niedersachsen",
  NW: "Nordrhein-Westfalen",
  RP: "Rheinland-Pfalz",
  SL: "Saarland",
  SN: "Sachsen",
  ST: "Sachsen-Anhalt",
  SH: "Schleswig-Holstein",
  TH: "Thüringen",
};

const stateOptions: [string, string][] = (
  Object.keys(stateNames) as GermanState[]
).map((code) => [code, `${code} · ${stateNames[code]}`]);

export function ReminderSettings() {
  const me = useMe();
  const { config } = useTimeSettings();
  const prefQuery = useQuery(opQuery("time.preferences", {}));
  const pref = prefQuery.data;
  if (!pref || !config) {
    return (
      <TimeSection title="Erinnerungen, Schutz und Bundesland">
        <Quiet>Persönliche Zeiteinstellungen werden geladen …</Quiet>
      </TimeSection>
    );
  }
  return (
    <TimeSection title="Erinnerungen, Schutz und Bundesland">
      <ReminderForm
        key={`${pref.actor}:${pref.workStart}:${pref.workEnd}:${pref.reminderEnabled}:${pref.reminderAfterMinutes}:${pref.reminderMaxPerDay}:${pref.cutoffTime ?? ""}:${pref.longRunMinutes}:${pref.holidayState ?? ""}:${config.holidayState}`}
        pref={pref}
        workspaceState={config.holidayState}
        isOwner={me.role === "owner"}
      />
    </TimeSection>
  );
}

function ReminderForm({
  pref,
  workspaceState,
  isOwner,
}: {
  pref: {
    reminderEnabled: boolean;
    workStart: string;
    workEnd: string;
    reminderAfterMinutes: number;
    reminderMaxPerDay: number;
    cutoffTime: string | null;
    longRunMinutes: number;
    holidayState: string | null;
    effectiveHolidayState: GermanState;
  };
  workspaceState: string;
  isOwner: boolean;
}) {
  const [enabled, setEnabled] = useState(pref.reminderEnabled);
  const [workStart, setWorkStart] = useState(pref.workStart);
  const [workEnd, setWorkEnd] = useState(pref.workEnd);
  const [afterMin, setAfterMin] = useState(String(pref.reminderAfterMinutes));
  const [maxPerDay, setMaxPerDay] = useState(String(pref.reminderMaxPerDay));
  const [cutoff, setCutoff] = useState(pref.cutoffTime ?? "");
  const [longRunHours, setLongRunHours] = useState(
    String(Math.round((pref.longRunMinutes / 60) * 10) / 10),
  );
  const [personState, setPersonState] = useState(pref.holidayState ?? "");
  const [wsState, setWsState] = useState(workspaceState);
  const [error, setError] = useState("");
  const { write, busy } = useTimeWrite();
  const idStart = useId();
  const idEnd = useId();
  const idAfter = useId();
  const idMax = useId();
  const idCutoff = useId();
  const idLong = useId();

  async function submit(event: FormEvent) {
    event.preventDefault();
    setError("");
    const longMinutes = Math.round(Number(longRunHours.replace(",", ".")) * 60);
    if (
      !Number.isFinite(longMinutes) ||
      longMinutes < 60 ||
      longMinutes > 1440
    ) {
      setError(
        "Gib für die maximale Laufzeit einen Wert zwischen 1 und 24 Stunden ein.",
      );
      return;
    }
    try {
      await write(
        "time.preferences_update",
        {
          reminderEnabled: enabled,
          workStart,
          workEnd,
          reminderAfterMinutes: Number(afterMin),
          reminderMaxPerDay: Number(maxPerDay),
          cutoffTime: cutoff.trim() || null,
          longRunMinutes: longMinutes,
          holidayState: personState ? (personState as GermanState) : null,
        },
        "Persönliche Zeiteinstellungen gespeichert",
      );
      if (isOwner && wsState !== workspaceState) {
        await write(
          "time.settings_update",
          { holidayState: wsState as GermanState },
          "Bundesland des Arbeitsbereichs gespeichert",
        );
      }
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <form className="space-y-3" onSubmit={(event) => void submit(event)}>
      <label className="time-toggle">
        <input
          type="checkbox"
          checked={enabled}
          onChange={(event) => setEnabled(event.target.checked)}
        />{" "}
        Erinnern, wenn in meiner Arbeitszeit kein Timer läuft
      </label>
      <div className="grid gap-3 sm:grid-cols-2">
        <label htmlFor={idStart} className="time-field">
          Arbeitszeit Beginn
          <Input
            id={idStart}
            type="time"
            required
            value={workStart}
            onChange={(event) => setWorkStart(event.target.value)}
          />
        </label>
        <label htmlFor={idEnd} className="time-field">
          Arbeitszeit Ende
          <Input
            id={idEnd}
            type="time"
            required
            value={workEnd}
            onChange={(event) => setWorkEnd(event.target.value)}
          />
        </label>
        <label htmlFor={idAfter} className="time-field">
          Erinnern nach (Minuten ohne Timer)
          <Input
            id={idAfter}
            type="number"
            min={5}
            max={480}
            required
            value={afterMin}
            onChange={(event) => setAfterMin(event.target.value)}
          />
        </label>
        <label htmlFor={idMax} className="time-field">
          Maximal pro Tag
          <Input
            id={idMax}
            type="number"
            min={0}
            max={20}
            required
            value={maxPerDay}
            onChange={(event) => setMaxPerDay(event.target.value)}
          />
        </label>
        <label htmlFor={idCutoff} className="time-field">
          Tages-Cut-off für laufende Timer (leer = aus)
          <Input
            id={idCutoff}
            type="time"
            value={cutoff}
            onChange={(event) => setCutoff(event.target.value)}
          />
        </label>
        <label htmlFor={idLong} className="time-field">
          Langlauf-Warnung nach (Stunden)
          <Input
            id={idLong}
            inputMode="decimal"
            required
            value={longRunHours}
            onChange={(event) => setLongRunHours(event.target.value)}
          />
        </label>
      </div>
      <div className="grid gap-3 sm:grid-cols-2">
        <ChoiceField
          label="Mein Bundesland (Feiertage)"
          value={personState}
          onChange={setPersonState}
          options={[
            [
              "",
              `Arbeitsbereich (${workspaceState} · ${stateNames[workspaceState as GermanState] ?? workspaceState})`,
            ],
            ...stateOptions,
          ]}
        />
        {isOwner && (
          <ChoiceField
            label="Bundesland im Arbeitsbereich"
            value={wsState}
            onChange={setWsState}
            options={stateOptions}
          />
        )}
      </div>
      <p className="text-[12px] text-text-3">
        Keine Erinnerungen nachts, am Wochenende, an Feiertagen oder bei
        Abwesenheit.
      </p>
      <FieldMessage>{error}</FieldMessage>
      <Button type="submit" variant="secondary" disabled={busy}>
        Schutz & Erinnerungen speichern
      </Button>
    </form>
  );
}

export function ReminderInboxLines({ items }: { items: InboxItem[] }) {
  const { write, busy } = useTimeWrite();
  const reminders = items.filter((item) => item.kind === "time_reminder");
  if (!reminders.length) return null;
  return (
    <section aria-label="Timer-Erinnerungen" className="my-3 space-y-2.5">
      {reminders.map((item) => {
        const meta = (item.meta ?? {}) as {
          idleMinutes?: number;
          lastTaskNum?: number | null;
          lastTaskTitle?: string | null;
          lastProjectSlug?: string | null;
          lastProjectName?: string | null;
          lastEntryId?: string | null;
        };
        const hint = meta.lastTaskTitle
          ? `Z-${meta.lastTaskNum} · ${meta.lastTaskTitle}`
          : (meta.lastProjectName ?? "Letzte Aufgabe");
        const canStart = Boolean(
          meta.lastEntryId || meta.lastTaskNum || meta.lastProjectSlug,
        );
        return (
          <article
            key={item.id}
            className="glass-tile flex flex-wrap items-start gap-3 rounded-panel border border-line p-4"
          >
            <span className="mt-1 text-strom">
              <IconClock size={18} />
            </span>
            <div className="min-w-0 flex-1">
              <h2 className="text-title font-semibold">
                {item.title ?? "Kein Timer läuft"}
              </h2>
              <p className="text-meta text-text-2">
                {meta.idleMinutes
                  ? `Seit ${meta.idleMinutes} Min. läuft nichts`
                  : "Kein laufender Timer"}
                {canStart ? ` · ${hint}` : ""}
              </p>
              <div className="mt-2 flex flex-wrap items-center gap-2">
                {canStart && (
                  <Button
                    size="sm"
                    variant="primary"
                    icon={<IconPlay size={14} />}
                    disabled={busy}
                    onClick={() => {
                      void write(
                        "time.start",
                        meta.lastEntryId
                          ? { from: meta.lastEntryId }
                          : meta.lastTaskNum
                            ? { task: meta.lastTaskNum }
                            : { project: meta.lastProjectSlug ?? undefined },
                        "Timer gestartet",
                      ).catch((err) => toast.error(errorText(err)));
                    }}
                  >
                    Timer starten
                  </Button>
                )}
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={busy}
                  onClick={() => {
                    void write(
                      "inbox.clear",
                      { id: item.id, action: "read" },
                      "Erinnerung ausgeblendet",
                    ).catch((err) => toast.error(errorText(err)));
                  }}
                >
                  Gelesen
                </Button>
              </div>
            </div>
          </article>
        );
      })}
    </section>
  );
}
