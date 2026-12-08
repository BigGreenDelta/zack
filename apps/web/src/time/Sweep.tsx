import { useQueries, useQuery } from "@tanstack/react-query";
import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { errorText, opQuery } from "../lib/api";
import { useActors } from "../shell/data";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";
import { Kbd } from "../ui/Kbd";
import { toast } from "../ui/Toast";
import { useTimeWrite } from "./actions";
import {
  duration,
  type Finding,
  findingText,
  plusDays,
  weekNumber,
} from "./model";

type Pending = { id: string; person: string | null; week: string };
const short = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
const serious = (severity: string) => severity !== "info";

/**
 * Freigaben: submitted weeks one card at a time, like the Inbox. → approves,
 * ← gives back with one line, ↓ is later. Clean weeks go in one sweep.
 */
export function Sweep({
  pending,
  open,
}: {
  pending: Pending[];
  open: (review: { actor: string; week: string }) => void;
}) {
  const weeks = pending.filter((item): item is Pending & { person: string } =>
    Boolean(item.person),
  );
  const [later, setLater] = useState<string[]>([]);
  const order = [
    ...weeks.filter((item) => !later.includes(item.id)),
    ...weeks.filter((item) => later.includes(item.id)),
  ];
  const audits = useQueries({
    queries: weeks.map((item) =>
      opQuery("time.audit", {
        actor: item.person,
        from: item.week,
        to: plusDays(item.week, 6),
      }),
    ),
  });
  const findings = new Map(
    weeks.map((item, i) => [
      item.id,
      audits[i].data?.findings.filter((finding) => serious(finding.severity)),
    ]),
  );
  // Each approval names the version its findings were read from.
  const revisions = new Map(
    weeks.map((item, i) => [item.id, audits[i].data?.revision]),
  );
  const clean = weeks.filter(
    (item) => findings.get(item.id)?.length === 0 && revisions.get(item.id),
  );
  const { writeAll, busy } = useTimeWrite();
  const current = order[0];
  if (!weeks.length)
    return (
      <p className="px-1 py-2 text-meta text-text-2">
        Keine Woche wartet auf Freigabe.
      </p>
    );
  return (
    <section aria-label="Freigaben" className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2 px-1">
        <h2 className="text-title font-semibold">
          Freigaben{" "}
          <span className="ml-1 font-mono text-meta text-text-2">
            {weeks.length}
          </span>
        </h2>
        {clean.length > 1 && (
          <Button
            variant="secondary"
            disabled={busy}
            onClick={() =>
              void writeAll(
                clean.map((item) => ({
                  name: "time.approve",
                  input: {
                    actor: item.person,
                    week: item.week,
                    revision: revisions.get(item.id),
                  },
                })),
                (done, changed) =>
                  `${done} ${done === 1 ? "Woche" : "Wochen"} freigegeben${changed ? ` · ${changed} seitdem geändert, sieh sie dir noch mal an` : ""}`,
              )
            }
          >
            Alle ohne Auffälligkeiten freigeben ({clean.length})
          </Button>
        )}
      </div>
      {current && (
        <div className="relative">
          <WeekCard
            key={current.id}
            item={current}
            findings={findings.get(current.id)}
            rest={order.length - 1}
            later={() =>
              setLater((list) => [
                ...list.filter((id) => id !== current.id),
                current.id,
              ])
            }
            open={() => open({ actor: current.person, week: current.week })}
          />
        </div>
      )}
    </section>
  );
}

function WeekCard({
  item,
  findings,
  rest,
  later,
  open,
}: {
  item: Pending & { person: string };
  findings?: Finding[];
  rest: number;
  later: () => void;
  open: () => void;
}) {
  const actors = useActors();
  const person = actors.byHandle.get(item.person);
  const sheet = useQuery(
    opQuery("time.week", { actor: item.person, week: item.week }),
  ).data;
  const { write, busy } = useTimeWrite();
  const [returning, setReturning] = useState(false);
  const [note, setNote] = useState("");
  const card = useRef<HTMLElement>(null);
  const id = useId();
  const name = person?.name ?? item.person;
  // The next card takes the keys, unless the person is typing somewhere.
  useEffect(() => {
    const active = document.activeElement;
    if (
      !active?.matches("input, textarea, select, [contenteditable='true']") ||
      active.closest("article")
    )
      card.current?.focus({ preventScroll: true });
  }, []);
  // Target hours show only for people who set them.
  const targets = sheet?.target ?? null;
  const target = targets?.reduce((sum, value) => sum + value, 0) ?? null;
  const max = Math.max(1, ...(targets ?? [1]), ...(sheet?.dayTotals ?? [1]));
  // Approve what the card shows: the server refuses a week changed since.
  const approve = () =>
    sheet &&
    void write(
      "time.approve",
      { actor: item.person, week: item.week, revision: sheet.revision },
      `KW ${weekNumber(item.week)} von ${name} freigegeben`,
    ).catch((error) => toast.error(errorText(error)));
  const giveBack = () => {
    if (!note.trim()) return setReturning(true);
    void write(
      "time.reject",
      { actor: item.person, week: item.week, note: note.trim() },
      `KW ${weekNumber(item.week)} an ${name} zurückgegeben`,
    ).catch((error) => toast.error(errorText(error)));
  };
  function keys(event: KeyboardEvent<HTMLElement>) {
    if (event.target !== event.currentTarget || busy) return;
    if (event.key === "ArrowRight" || event.key === "Enter") approve();
    else if (event.key === "ArrowLeft") setReturning(true);
    else if (event.key === "ArrowDown") later();
    else return;
    event.preventDefault();
  }
  return (
    <article
      ref={card}
      // biome-ignore lint/a11y/noNoninteractiveTabindex: the card takes the decision keys, like the Inbox.
      tabIndex={0}
      onKeyDown={keys}
      aria-label={`${name}, KW ${weekNumber(item.week)}. Pfeil rechts gibt frei, links gibt zurück, unten später.`}
      className="glass-tile relative space-y-4 rounded-stack border border-line p-5 outline-none focus-visible:ring-2 focus-visible:ring-strom sm:p-6"
    >
      <div className="flex items-center gap-3">
        {person && <Avatar actor={person} />}
        <div className="min-w-0 flex-1">
          <p className="truncate text-title font-semibold">{name}</p>
          <p className="text-meta text-text-2">
            KW {weekNumber(item.week)}
            {rest > 0 && ` · noch ${rest} danach`}
          </p>
        </div>
        <p className="shrink-0 text-right font-mono tabular-nums">
          <span className="text-lede text-text">
            {duration(sheet?.totalSeconds)}
          </span>
          {target !== null && (
            <span className="block text-meta text-text-2">
              von {duration(target)}
            </span>
          )}
        </p>
      </div>
      <div className="grid h-16 grid-cols-7 items-end gap-2" aria-hidden>
        {(sheet?.days ?? []).map((day, i) => {
          const seconds = sheet?.dayTotals[i] ?? 0;
          const dayTarget = targets?.[i] ?? 0;
          return (
            <div key={day} className="flex h-full flex-col justify-end gap-1">
              <div
                className={`mx-auto w-full max-w-7 rounded-[4px] ${dayTarget && !seconds ? "border border-dashed border-line-strong" : "bg-strom/45"}`}
                style={{
                  height: `${Math.max(dayTarget && !seconds ? 22 : 3, (100 * (seconds || (dayTarget ? max * 0.22 : 0))) / max)}%`,
                }}
              />
              <span className="text-center text-[11.5px] text-text-3">
                {short[i]}
              </span>
            </div>
          );
        })}
      </div>
      {findings === undefined ? (
        <p className="text-meta text-text-3">Wird geprüft …</p>
      ) : findings.length ? (
        <ul className="space-y-1 text-meta text-bernstein">
          {findings.slice(0, 3).map((finding) => (
            <li
              key={`${finding.kind}-${finding.entries.join()}-${finding.date}`}
            >
              {findingText(finding)}
            </li>
          ))}
          {findings.length > 3 && (
            <li className="text-text-2">und {findings.length - 3} weitere</li>
          )}
        </ul>
      ) : (
        <p className="text-meta text-minze">Keine Auffälligkeiten.</p>
      )}
      {returning && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            giveBack();
          }}
          className="flex gap-2"
        >
          <label htmlFor={id} className="sr-only">
            Was soll geprüft werden?
          </label>
          <Input
            id={id}
            autoFocus
            value={note}
            placeholder="Was soll geprüft werden?"
            onChange={(event) => setNote(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.stopPropagation();
                setReturning(false);
                card.current?.focus();
              }
            }}
          />
          <Button
            type="submit"
            variant="secondary"
            disabled={busy || !note.trim()}
          >
            Zurückgeben
          </Button>
        </form>
      )}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Button size="sm" variant="ghost" onClick={open}>
          Alle Einträge
        </Button>
        <div className="flex flex-wrap gap-1.5">
          {!returning && (
            <Button
              variant="ghost"
              disabled={busy}
              onClick={() => setReturning(true)}
            >
              Zurückgeben <Kbd keys={["←"]} />
            </Button>
          )}
          <Button variant="ghost" disabled={busy} onClick={later}>
            Später <Kbd keys={["↓"]} />
          </Button>
          <Button variant="primary" disabled={busy} onClick={approve}>
            Freigeben <Kbd keys={["→"]} />
          </Button>
        </div>
      </div>
    </article>
  );
}
