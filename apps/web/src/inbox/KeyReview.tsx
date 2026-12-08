import type { OpOutput } from "@zack/core";
import { listNames, until } from "../keys/model";
import { op } from "../lib/api";
import { toast } from "../ui/Toast";
import type { CardOption, Card as InboxCard } from "./contract";

type Request = OpOutput<"request.list">["requests"][number];
type Review = NonNullable<NonNullable<Request["approval"]>["review"]>;
type Card = NonNullable<Review["card"]>;

export const minutesText = (minutes: number) =>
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
export async function outcome(batch: string, agent: string, next?: string) {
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

/** What the person decides on, in full: when the time starts, who decided before, who decides after. */
export function keyFacts(card: Card, stage: Review["stage"]) {
  const next = card.items.find((i) => i.next)?.next;
  const time = minutesText(card.minutes);
  const facts = [
    { name: "Wofür", value: card.reason },
    {
      name: "Ab wann",
      value: `Die ${time} ${time.startsWith("1 ") ? "läuft" : "laufen"} ab ${
        next
          ? `der Freigabe durch ${next.name}`
          : stage === "owner" || !card.items.some((i) => i.next)
            ? "deiner Freigabe"
            : "der letzten Freigabe"
      }, nicht ab jetzt.`,
    },
  ];
  if (card.vouched)
    facts.push({
      name: "Schon entschieden",
      value: `${card.person.name} hat zugestimmt${
        card.vouched.removed.length
          ? ` und ${listNames(card.vouched.removed)} herausgenommen`
          : ""
      }.`,
    });
  if (next)
    facts.push({
      name: "Danach",
      value: `Über ${listNames(card.items.filter((i) => i.next).flatMap((i) => i.keys))} entscheidet noch ${next.name}, weil es die Sammlung von ${next.name} ist.`,
    });
  for (const item of card.items)
    facts.push({
      name: item.personal
        ? `${item.owner.name}s eigene Schlüssel`
        : item.bundle,
      value: `${listNames(item.keys)}${item.purpose && !item.personal ? ` · ${item.purpose}` : ""}`,
    });
  if (card.machine) facts.push({ name: "Rechner", value: card.machine });
  if (card.task !== null)
    facts.push({ name: "Aufgabe", value: `Z-${card.task}` });
  return facts;
}

/**
 * A key request as an Inbox card: one sentence, the facts in full, a
 * checkbox per key, approve (all or the ticked ones) or decline, and a note
 * the agent reads with a refusal. Nothing here can be undone from history.
 */
export function keyReviewCard({
  base,
  review,
  card,
  me,
  values,
  toggle,
  answer,
}: {
  base: Omit<InboxCard, "title" | "options" | "eyebrow">;
  review: Review;
  card: Card;
  me: string;
  values: string[];
  toggle: (name: string) => void;
  answer: (input: {
    verdict: "yes" | "no";
    approvedKeys?: string[];
    reply?: string;
  }) => Promise<unknown>;
}): InboxCard {
  const agent =
    card.agent.kind === "agent" ? `@${card.agent.handle}` : card.person.name;
  const next = card.items.find((i) => i.next)?.next;
  const all = values.length === review.keys.length;
  const decide = async (input: Parameters<typeof answer>[0]) => {
    await answer(input);
    toast(await outcome(review.batch, agent, next?.name));
  };
  const approve: CardOption = {
    label: all
      ? review.keys.length === 1
        ? "Freigeben"
        : "Alle freigeben"
      : `${values.length} von ${review.keys.length} freigeben`,
    hint: next ? `danach ${next.name}` : minutesText(card.minutes),
    tone: "primary",
    swipe: "right",
    // Approved keys can be fetched at once: a bare swipe only arms it.
    arm: true,
    undo: "none",
    run: () => decide({ verdict: "yes", approvedKeys: values }),
  };
  return {
    ...base,
    eyebrow: "Schlüssel-Anfrage",
    chip: "gold",
    title: keySentence(card, review.stage, me),
    ask: values.length
      ? undefined
      : "Kein Schlüssel ausgewählt. Wähle mindestens einen oder lehne ab.",
    facts: keyFacts(card, review.stage),
    selection: {
      legend: "Welche Schlüssel",
      choices: review.keys,
      values,
      recommended: null,
      toggle,
    },
    options: [
      ...(values.length ? [approve] : []),
      {
        label: "Ablehnen",
        tone: "danger",
        swipe: "left",
        undo: "none",
        run: () => decide({ verdict: "no" }),
      },
    ],
    replies: [
      {
        label: `Ablehnen mit Nachricht an ${agent}`,
        placeholder: "Was soll anders sein? z. B. „Nur 5 Minuten“",
        note: `${agent} liest sie mit der Ablehnung.`,
        maxLength: 240,
        undo: "none",
        run: (note) => decide({ verdict: "no", reply: note }),
      },
    ],
  };
}
