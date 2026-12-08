import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { errorText, opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { FieldMessage, Input } from "../ui/Input";
import { toast } from "../ui/Toast";
import { useTimeWrite } from "./actions";
import { dayLabel } from "./model";

export const awayLabels = {
  vacation: "Urlaub",
  sick: "Krank",
  other: "Abwesend",
} as const;
type Kind = keyof typeof awayLabels;

/**
 * Urlaub, krank or away: a fact, not a target. Days off leave the week's
 * workdays, the reminders and the audit.
 */
export function Away({ day, close }: { day: string; close: () => void }) {
  const me = useMe();
  const { write, busy } = useTimeWrite();
  const [kind, setKind] = useState<Kind>("vacation");
  const [from, setFrom] = useState(day);
  const [to, setTo] = useState(day);
  const [half, setHalf] = useState(false);
  const [message, setMessage] = useState("");
  const fromId = useId();
  const toId = useId();
  const year = day.slice(0, 4);
  const list =
    useQuery(
      opQuery("time.absence_list", {
        actor: me.handle,
        from: `${year}-01-01`,
        to: `${year}-12-31`,
      }),
    ).data ?? [];
  async function save(event: FormEvent) {
    event.preventDefault();
    setMessage("");
    try {
      await write(
        "time.absence_add",
        { kind, from, to: half ? from : to, halfDay: half },
        `${awayLabels[kind]} eingetragen`,
      );
      close();
    } catch (error) {
      setMessage(errorText(error));
    }
  }
  return (
    <form className="space-y-4 p-5 pt-3" onSubmit={(event) => void save(event)}>
      {/* biome-ignore lint/a11y/useSemanticElements: a segmented control of buttons. */}
      <div className="segmented" role="group" aria-label="Art">
        {(Object.keys(awayLabels) as Kind[]).map((id) => (
          <button
            key={id}
            type="button"
            className="segment"
            aria-pressed={kind === id}
            onClick={() => setKind(id)}
          >
            {awayLabels[id]}
          </button>
        ))}
      </div>
      <div className="flex flex-wrap items-end gap-3">
        <label htmlFor={fromId} className="time-field">
          Von
          <Input
            id={fromId}
            type="date"
            value={from}
            onChange={(event) => {
              setFrom(event.target.value);
              if (event.target.value > to) setTo(event.target.value);
            }}
          />
        </label>
        {!half && (
          <label htmlFor={toId} className="time-field">
            Bis
            <Input
              id={toId}
              type="date"
              value={to}
              min={from}
              onChange={(event) => setTo(event.target.value)}
            />
          </label>
        )}
        <label className="time-toggle">
          <input
            type="checkbox"
            checked={half}
            onChange={(event) => setHalf(event.target.checked)}
          />{" "}
          Halber Tag
        </label>
      </div>
      <FieldMessage>{message}</FieldMessage>
      <div className="flex justify-end gap-2">
        <Button variant="ghost" onClick={close}>
          Abbrechen
        </Button>
        <Button type="submit" variant="primary" disabled={busy}>
          {awayLabels[kind]} eintragen
        </Button>
      </div>
      {list.length > 0 && (
        <div className="space-y-1 border-t border-line pt-3">
          <p className="text-meta text-text-2">{year}</p>
          {list.map((item) => (
            <div
              key={item.id}
              className="flex items-center justify-between gap-2 text-meta"
            >
              <span>
                {awayLabels[item.kind]}
                {item.halfDay && " ½"} · {dayLabel(item.fromDate)}
                {item.toDate !== item.fromDate && ` – ${dayLabel(item.toDate)}`}
              </span>
              <Button
                size="sm"
                variant="ghost"
                disabled={busy}
                onClick={() =>
                  void write(
                    "time.absence_delete",
                    { id: item.id },
                    "Abwesenheit entfernt",
                  ).catch((error) => toast.error(errorText(error)))
                }
              >
                Entfernen
              </Button>
            </div>
          ))}
        </div>
      )}
    </form>
  );
}
