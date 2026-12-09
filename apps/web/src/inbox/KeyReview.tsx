import type { OpOutput } from "@zack/core";
import { fieldLimits } from "@zack/core/text-limits";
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

/**
 * Full: "Dein Agent @funke möchte SPEECH_KEY und SEARCH_KEY 10 Minuten lang nutzen."
 * Short (card title, the chip already says whose agent and the line below says how long):
 * "@funke möchte SPEECH_KEY und SEARCH_KEY nutzen."
 */
export function keySentence(
  card: Card,
  stage: Review["stage"],
  me: string,
  short = false,
) {
  const all = card.items.flatMap((i) => i.keys);
  const keys =
    short && all.length > 2 ? `${all.length} Schlüssel` : listNames(all);
  const time = short ? "" : ` ${minutesText(card.minutes)} lang`;
  if (card.agent.kind !== "agent")
    return `${card.person.id === me ? "Du möchtest" : `${card.person.name} möchte`} ${keys}${time} nutzen.`;
  if (short) return `@${card.agent.handle} möchte ${keys} nutzen.`;
  return stage === "person" || card.person.id === me
    ? `Dein Agent @${card.agent.handle} möchte ${keys}${time} nutzen.`
    : `@${card.agent.handle}, der Agent von ${card.person.name}, möchte ${keys}${time} nutzen.`;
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

/**
 * When each key's time starts: at this approval for keys this person
 * decides alone, after the bundle owner's for the others. `ticked` limits
 * it to the keys still chosen on the card.
 */
export function keyTiming(card: Card, ticked?: string[]) {
  const time = minutesText(card.minutes);
  const chosen = (keys: string[]) =>
    ticked ? keys.filter((k) => ticked.includes(k)) : keys;
  const now = card.items.filter((i) => !i.next).flatMap((i) => chosen(i.keys));
  const later = new Map<string, string[]>();
  for (const i of card.items)
    if (i.next && chosen(i.keys).length)
      later.set(i.next.name, [
        ...(later.get(i.next.name) ?? []),
        ...chosen(i.keys),
      ]);
  if (!later.size) return `Gilt ${time} ab deiner Freigabe.`;
  if (!now.length && later.size === 1) {
    const [name] = later.keys();
    return `Gilt ${time}, sobald auch ${name} freigibt, denn es ist die Sammlung von ${name}.`;
  }
  const parts = [
    ...(now.length
      ? [
          `${listNames(now)} ${now.length > 1 ? "gelten" : "gilt"} ab deiner Freigabe`,
        ]
      : []),
    ...[...later].map(
      ([name, keys]) => `${listNames(keys)} erst, wenn auch ${name} freigibt`,
    ),
  ];
  return `Je ${time}: ${parts.join(", ")}.`;
}

/** What the person decides on, in full: who decided before, which collection, which machine and task. */
export function keyFacts(card: Card) {
  const facts: { name: string; value: string }[] = [];
  if (card.vouched)
    facts.push({
      name: "Schon entschieden",
      value: `${card.person.name} hat zugestimmt${
        card.vouched.removed.length
          ? ` und ${listNames(card.vouched.removed)} herausgenommen`
          : ""
      }.`,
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
    title: keySentence(card, review.stage, me, true),
    why: `Wofür: ${card.reason}`,
    ask: values.length
      ? keyTiming(card, values)
      : "Kein Schlüssel ausgewählt. Wähle mindestens einen oder lehne ab.",
    facts: keyFacts(card),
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
        label: "Mit Nachricht ablehnen",
        placeholder: `Nachricht an ${agent}`,
        note: `${agent} liest sie mit der Ablehnung.`,
        maxLength: fieldLimits.requestReply,
        undo: "none",
        run: (note) => decide({ verdict: "no", reply: note }),
      },
    ],
  };
}
