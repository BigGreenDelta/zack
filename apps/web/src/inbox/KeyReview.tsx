import { useQueryClient } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { useEffect, useRef, useState } from "react";
import { listNames, until } from "../keys/model";
import { errorText, op } from "../lib/api";
import { useMe } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Input } from "../ui/Input";
import { Kbd } from "../ui/Kbd";
import { toast } from "../ui/Toast";

type Request = OpOutput<"request.list">["requests"][number];
type Review = NonNullable<NonNullable<Request["approval"]>["review"]>;
type Card = NonNullable<Review["card"]>;

const minutesText = (minutes: number) =>
  minutes % 1440 === 0
    ? `${minutes / 1440} ${minutes === 1440 ? "Tag" : "Tage"}`
    : minutes % 60 === 0
      ? `${minutes / 60} ${minutes === 60 ? "Stunde" : "Stunden"}`
      : `${minutes} ${minutes === 1 ? "Minute" : "Minuten"}`;

/** "Dein Agent @funke möchte SPEECH_KEY und SEARCH_KEY 10 Minuten lang nutzen." */
export function keySentence(card: Card, stage: Review["stage"], me: string) {
  const keys = listNames(card.items.flatMap((i) => i.keys));
  const time = `${minutesText(card.minutes)} lang`;
  if (card.agent.kind !== "agent")
    return `${card.person.id === me ? "Du möchtest" : `${card.person.name} möchte`} ${keys} ${time} nutzen.`;
  return stage === "person" || card.person.id === me
    ? `Dein Agent @${card.agent.handle} möchte ${keys} ${time} nutzen.`
    : `@${card.agent.handle}, der Agent von ${card.person.name}, möchte ${keys} ${time} nutzen.`;
}

/** The confirmation after a decision, from the request's current state. */
async function outcome(batch: string, agent: string, next?: string) {
  const status = await op("key.status", { id: batch }).catch(() => null);
  if (!status) return "Gespeichert.";
  const ready = status.items.filter(
    (i) => i.state === "ready" && i.selected.length,
  );
  const waiting = status.items.filter(
    (i) => i.state === "owner" || i.state === "person",
  );
  const parts: string[] = [];
  if (ready.length) {
    const ends = ready.map((i) => i.expiresAt).filter(Boolean) as string[];
    parts.push(
      `${listNames(ready.flatMap((i) => i.selected))} für ${agent} freigegeben${ends.length ? `, bis ${until(ends.toSorted()[0])}` : ""}.`,
    );
  }
  if (waiting.length)
    parts.push(
      `Zugestimmt. Über ${listNames(waiting.flatMap((i) => i.selected))} entscheidet jetzt noch ${next ?? "die zuständige Person"}.`,
    );
  if (!ready.length && !waiting.length)
    parts.push(`Anfrage von ${agent} abgelehnt.`);
  return parts.join(" ");
}

/**
 * A key request as a sentence: whose agent wants which keys, for what, for
 * how long and from when; what the agent's person already decided when this
 * card goes to a key's owner. Approve all or some with one click (Enter on
 * the first card), or decline.
 */
export function KeyReviewCard({
  row,
  review,
  first,
}: {
  row: Request;
  review: Review & { card: Card };
  first: boolean;
}) {
  const me = useMe();
  const client = useQueryClient();
  const openTask = useOpenTask();
  const { card, stage } = review;
  const [selected, setSelected] = useState<string[]>(review.keys);
  const [note, setNote] = useState("");
  const [writing, setWriting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const agent =
    card.agent.kind === "agent" ? `@${card.agent.handle}` : card.person.name;
  const next = card.items.find((i) => i.next)?.next;
  const decide = async (yes: boolean) => {
    if (busy || (yes && !selected.length)) return;
    setBusy(true);
    setError(null);
    try {
      await op("request.answer", {
        id: row.id,
        verdict: yes ? "yes" : "no",
        ...(yes ? { approvedKeys: selected } : {}),
        ...(note.trim() ? { reply: note.trim() } : {}),
      });
      toast(await outcome(review.batch, agent, next?.name));
      await client.invalidateQueries({ queryKey: ["op"] });
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
    }
  };
  // Enter takes the recommended action, as on the other cards.
  const approve = useRef(decide);
  approve.current = decide;
  useEffect(() => {
    if (!first) return;
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (
        event.key !== "Enter" ||
        event.defaultPrevented ||
        event.repeat ||
        document.querySelector("[role=dialog]") ||
        (target &&
          target !== document.body &&
          target.matches(
            "input, textarea, select, button, a, [contenteditable]",
          ))
      )
        return;
      event.preventDefault();
      void approve.current(true);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [first]);

  const all = selected.length === review.keys.length;
  const decided = row.state !== "pending";
  return (
    <article
      aria-label="Schlüssel-Anfrage"
      className="glass-tile my-3 grid min-w-0 grid-cols-[minmax(0,1fr)] gap-4 rounded-[22px] p-5 max-sm:p-4"
    >
      <div className="grid grid-cols-[minmax(0,1fr)] gap-1.5">
        <p className="text-meta text-text-3">Schlüssel-Anfrage</p>
        <h2 className="text-panel leading-[1.25] font-semibold text-balance [overflow-wrap:anywhere]">
          {keySentence(card, stage, me.id)
            .split(/(@[\w-]+)/)
            .map((part, i) =>
              part.startsWith("@") ? (
                <span
                  // biome-ignore lint/suspicious/noArrayIndexKey: fixed split of one sentence
                  key={i}
                  className="font-mono text-[0.88em] whitespace-nowrap"
                >
                  {part}
                </span>
              ) : (
                part
              ),
            )}
        </h2>
        <p className="text-body text-text-2">Wofür: {card.reason}</p>
      </div>
      <ul className="grid grid-cols-[minmax(0,1fr)] gap-1 text-meta text-text-2 [overflow-wrap:anywhere]">
        <li>
          Die {minutesText(card.minutes)}{" "}
          {minutesText(card.minutes).startsWith("1 ") ? "läuft" : "laufen"} ab{" "}
          {next
            ? `der Freigabe durch ${next.name}`
            : stage === "owner" || !card.items.some((i) => i.next)
              ? "deiner Freigabe"
              : "der letzten Freigabe"}
          , nicht ab jetzt.
        </li>
        {card.vouched && (
          <li>
            {card.person.name} hat schon zugestimmt
            {card.vouched.removed.length
              ? ` und ${listNames(card.vouched.removed)} herausgenommen`
              : ""}
            .
          </li>
        )}
        {next && (
          <li>
            Danach entscheidet noch {next.name} über{" "}
            {listNames(card.items.filter((i) => i.next).flatMap((i) => i.keys))}
            , weil es die Sammlung von {next.name} ist.
          </li>
        )}
        {card.machine && <li>Auf dem Rechner {card.machine}.</li>}
        {card.task !== null && (
          <li>
            Für{" "}
            <button
              type="button"
              className="underline decoration-line-strong underline-offset-4"
              onClick={() => card.task !== null && openTask(card.task)}
            >
              Z-{card.task}
            </button>
            .
          </li>
        )}
      </ul>
      {decided ? (
        <p className="text-body text-text-2">
          {row.state === "fallback"
            ? "Nicht rechtzeitig beantwortet, nichts wurde freigegeben."
            : "Entschieden."}
        </p>
      ) : (
        <>
          <fieldset className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-1">
            <legend className="sr-only">Welche Schlüssel</legend>
            {card.items.flatMap((item) =>
              item.keys.map((name) => (
                <label
                  key={name}
                  className={cx(
                    "flex min-h-12 cursor-pointer items-center gap-3 rounded-[14px] px-3 py-2 transition-colors duration-150 hover-fine:bg-fill-1",
                    selected.includes(name) ? "bg-fill-1" : "opacity-75",
                  )}
                >
                  <input
                    type="checkbox"
                    className="size-5 shrink-0 accent-[var(--color-strom)]"
                    checked={selected.includes(name)}
                    onChange={(event) => {
                      const checked = event.currentTarget.checked;
                      setSelected((current) =>
                        checked
                          ? [...current, name]
                          : current.filter((n) => n !== name),
                      );
                    }}
                  />
                  <span className="min-w-0 flex-1">
                    <span className="block font-mono [overflow-wrap:anywhere] text-[14px] text-text">
                      {name}
                    </span>
                    <span className="block truncate text-meta text-text-3">
                      {item.personal
                        ? `${item.owner.name}s eigene Schlüssel`
                        : `${item.bundle}${item.purpose ? ` · ${item.purpose}` : ""}`}
                    </span>
                  </span>
                </label>
              )),
            )}
          </fieldset>
          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="primary"
              className="min-h-10"
              disabled={busy || !selected.length}
              onClick={() => void decide(true)}
            >
              {all || !selected.length
                ? review.keys.length === 1
                  ? "Freigeben"
                  : "Alle freigeben"
                : `${selected.length} von ${review.keys.length} freigeben`}
              {first && <Kbd keys={["↵"]} />}
            </Button>
            <Button
              variant="danger"
              className="min-h-10"
              disabled={busy}
              onClick={() => void decide(false)}
            >
              Ablehnen
            </Button>
            {!writing && (
              <Button
                variant="ghost"
                size="sm"
                className="ml-auto"
                onClick={() => setWriting(true)}
              >
                Nachricht an {agent}
              </Button>
            )}
          </div>
          {!selected.length && (
            <p className="text-meta text-text-3">
              Kein Schlüssel ausgewählt. Wähle mindestens einen oder lehne ab.
            </p>
          )}
          {writing && (
            <Input
              autoFocus
              value={note}
              maxLength={240}
              aria-label={`Nachricht an ${agent}`}
              placeholder={`${agent} liest sie mit der Antwort, z. B. „Nur 5 Minuten“`}
              onChange={(event) => setNote(event.target.value)}
              className="text-base"
            />
          )}
          {error && (
            <p role="alert" className="text-meta text-[#ffb7a3]">
              {error}
            </p>
          )}
        </>
      )}
    </article>
  );
}
