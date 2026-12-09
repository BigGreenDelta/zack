import type { OpOutput } from "@zack/core";
import { fieldLimits } from "@zack/core/text-limits";
import { useState } from "react";
import { type Language, type Translate, useLanguage, useT } from "../i18n";
import { listNames, until } from "../keys/model";
import { op } from "../lib/api";
import { useMe } from "../shell/data";
import { useTaskActions } from "../tasks/actions";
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

type Item = Card["items"][number];
/** Where a key lives, in words: „praxis“, or someone's own keys. */
const collection = (item: Item) =>
  item.personal ? `den eigenen von ${item.owner.name}` : `„${item.bundle}“`;
/** The reference the server offers on the card: collection/NAME. */
const ref = (item: Item, key: string) => `${item.bundle}/${key}`;
/** Keys with their collection: "DATABASE_URL und STRIPE_KEY aus „praxis“". */
function fromCollections(items: { item: Item; keys: string[] }[]) {
  const parts = items.filter((p) => p.keys.length);
  return parts
    .map((p) => `${listNames(p.keys)} aus ${collection(p.item)}`)
    .join(" und ");
}

/**
 * Full: "Dein Agent @funke möchte DATABASE_URL und SPEECH_KEY aus „praxis“ 10 Minuten lang nutzen."
 * Short (card title, the chip already says whose agent and the line below says how long):
 * "@funke möchte 3 Schlüssel aus „praxis“ nutzen."
 */
export function keySentence(
  card: Card,
  stage: Review["stage"],
  me: string,
  short = false,
) {
  const all = card.items.flatMap((i) => i.keys);
  const keys =
    short && all.length > 2
      ? `${all.length} Schlüssel${card.items.length === 1 ? ` aus ${collection(card.items[0])}` : ""}`
      : fromCollections(card.items.map((item) => ({ item, keys: item.keys })));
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
 * decides alone, after the collection owner's for the others. `ticked`
 * limits it to the keys still chosen on the card (as collection/NAME, or a
 * bare name on cards from before collections).
 */
export function keyTiming(card: Card, ticked?: string[]) {
  const time = minutesText(card.minutes);
  const chosen = (item: Item) =>
    ticked
      ? item.keys.filter(
          (k) => ticked.includes(ref(item, k)) || ticked.includes(k),
        )
      : item.keys;
  // Several collections on one card: say which key comes from where.
  const named = (parts: Item[]) =>
    card.items.length > 1
      ? fromCollections(parts.map((item) => ({ item, keys: chosen(item) })))
      : listNames(parts.flatMap(chosen));
  const now = card.items.filter((i) => !i.next && chosen(i).length);
  const later = new Map<string, Item[]>();
  for (const i of card.items)
    if (i.next && chosen(i).length)
      later.set(i.next.name, [...(later.get(i.next.name) ?? []), i]);
  if (!later.size) return `Gilt ${time} ab deiner Freigabe.`;
  if (!now.length && later.size === 1) {
    const [name] = later.keys();
    return `Gilt ${time}, sobald auch ${name} freigibt, denn es ist die Sammlung von ${name}.`;
  }
  const count = now.flatMap(chosen).length;
  const parts = [
    ...(now.length
      ? [`${named(now)} ${count > 1 ? "gelten" : "gilt"} ab deiner Freigabe`]
      : []),
    ...[...later].map(
      ([name, items]) => `${named(items)} erst, wenn auch ${name} freigibt`,
    ),
  ];
  return `Je ${time}: ${parts.join(", ")}.`;
}

/**
 * What a "yes" on this card released, by key reference: keys from a
 * collection nobody else decides on are granted now; keys whose collection
 * owner decides next only wait for them. Names only, never values.
 */
export function releasedKeys(card: Card, selections: string[]) {
  const released: string[] = [];
  const waiting: { handle: string; keys: string[] }[] = [];
  for (const item of card.items) {
    // A card from before collections offers bare names.
    const keys = item.keys
      .filter(
        (k) => selections.includes(ref(item, k)) || selections.includes(k),
      )
      .map((k) => ref(item, k));
    if (!keys.length) continue;
    if (!item.next) released.push(...keys);
    else {
      const { handle } = item.next;
      const entry = waiting.find((w) => w.handle === handle);
      if (entry) entry.keys.push(...keys);
      else waiting.push({ handle, keys });
    }
  }
  return { released, waiting };
}

/** What the person decides on, in full: who decided before, which collection, which machine and task. */
const machineLabel = (
  t: Translate,
  machine: string | null,
  installation?: boolean,
) =>
  machine
    ? installation
      ? t("keyExtensions.verifiedInstallation", { machine })
      : t("keyExtensions.reportedMachine", { machine })
    : t("keyExtensions.anyMachine");

export function keyFacts(card: Card, t: Translate) {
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
        : `Sammlung ${item.bundle}`,
      value: `${listNames(item.keys)}${item.purpose && !item.personal ? ` · ${item.purpose}` : ""}`,
    });
  facts.push({
    name: t("keyExtensions.machine"),
    value: machineLabel(t, card.machine, card.installation),
  });
  if (card.task !== null)
    facts.push({ name: "Aufgabe", value: `Z-${card.task}` });
  return facts;
}

/**
 * The checkboxes, one group per collection: "praxis" over DATABASE_URL and
 * STRIPE_KEY. The value is what the server offered (collection/NAME, or a
 * bare name on cards from before collections); the box shows the name.
 */
export function keyGroups(card: Card, offered: string[]) {
  const groups = card.items.map((item) => ({
    heading: item.personal
      ? `${item.owner.name}s eigene Schlüssel`
      : `Sammlung ${item.bundle}`,
    choices: item.keys.flatMap((key) => {
      const value = [ref(item, key), key].find((v) => offered.includes(v));
      return value ? [{ value, label: key }] : [];
    }),
  }));
  const placed = groups.flatMap((g) => g.choices.map((c) => c.value));
  const rest = offered.filter((v) => !placed.includes(v));
  // Anything the card does not explain stays visible under its full name.
  if (rest.length)
    groups.push({
      heading: "Weitere",
      choices: rest.map((value) => ({ value, label: value })),
    });
  return groups.filter((g) => g.choices.length);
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
  t,
  language,
}: {
  base: Omit<InboxCard, "title" | "options" | "eyebrow">;
  review: Review;
  card: Card;
  t: Translate;
  language: Language;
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
  const extension =
    card.installation &&
    card.items.every(({ prior }) => prior && !prior.differences.length);
  const targetMachine = machineLabel(t, card.machine, card.installation);
  const priorLines = card.items.flatMap(({ bundle, prior }) =>
    prior
      ? [
          t("keyExtensions.prior", {
            collection: bundle,
            agent: prior.handle,
            machine: machineLabel(t, prior.machine, prior.installation),
            until: until(prior.until, undefined, language),
          }),
          ...prior.differences.map((difference) => {
            switch (difference) {
              case "names":
                return t("keyExtensions.namesDiffer", {
                  names: listNames(prior.names, language),
                });
              case "time":
                return t("keyExtensions.timeDiffers");
              case "scope":
                return t("keyExtensions.scopeDiffers");
              case "machine":
                return t("keyExtensions.machineDiffers");
              default:
                return "";
            }
          }),
        ]
      : [],
  );
  const timing = extension
    ? t("keyExtensions.extendPrompt", {
        agent: card.agent.handle,
        machine: targetMachine,
      })
    : values.length
      ? keyTiming(card, values)
      : "Kein Schlüssel ausgewählt. Wähle mindestens einen oder lehne ab.";
  const decide = async (input: Parameters<typeof answer>[0]) => {
    await answer(input);
    toast(await outcome(review.batch, agent, next?.name));
  };
  const approve: CardOption = {
    label: extension
      ? t("keyExtensions.extendButton")
      : all
        ? review.keys.length === 1
          ? "Freigeben"
          : "Alle freigeben"
        : `${values.length} von ${review.keys.length} freigeben`,
    hint: extension
      ? t("keyExtensions.expiryUnchanged")
      : next
        ? `danach ${next.name}`
        : minutesText(card.minutes),
    tone: "primary",
    swipe: "right",
    // Approved keys can be fetched at once: a bare swipe only arms it.
    arm: true,
    undo: "none",
    run: () =>
      decide({
        verdict: "yes",
        approvedKeys: extension ? review.keys : values,
      }),
  };
  return {
    ...base,
    eyebrow: "Schlüssel-Anfrage",
    chip: "gold",
    title: keySentence(card, review.stage, me, true),
    why: `Wofür: ${card.reason}`,
    ask: [...priorLines, timing].join("\n"),
    facts: keyFacts(card, t),
    selection: extension
      ? undefined
      : {
          legend: "Welche Schlüssel",
          choices: review.keys,
          values,
          groups: keyGroups(card, review.keys),
          recommended: null,
          toggle,
        },
    options: [
      ...(extension || values.length ? [approve] : []),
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

/** Whether a request is a key request that waits for this person's decision. */
export const waitingKeyReview = (row: Request, me: string) =>
  !!row.approval?.review?.card && row.ownerId === me && row.state === "pending";

/**
 * The one way to turn an open key request into its card, wherever it is
 * shown (the Inbox, the Keys page): the boxes start ticked, and the decision
 * is `request.answer`. Returns `undefined` for any other request.
 */
export function useKeyReviewCard() {
  const me = useMe();
  const t = useT();
  const language = useLanguage();
  const actions = useTaskActions();
  // Unticked keys per key request; every key starts ticked.
  const [unticked, setUnticked] = useState<Record<string, string[]>>({});
  return (
    row: Request,
    base: Omit<InboxCard, "title" | "options" | "eyebrow">,
  ): InboxCard | undefined => {
    const review = row.approval?.review;
    if (!review?.card) return undefined;
    const off = unticked[row.id] ?? [];
    return keyReviewCard({
      base,
      review,
      t,
      language,
      card: review.card,
      me: me.id,
      values: review.keys.filter((name) => !off.includes(name)),
      toggle: (name) =>
        setUnticked((all) => {
          const now = all[row.id] ?? [];
          return {
            ...all,
            [row.id]: now.includes(name)
              ? now.filter((n) => n !== name)
              : [...now, name],
          };
        }),
      answer: (input) =>
        actions.run({
          name: "request.answer",
          input: { id: row.id, ...input },
        }),
    });
  };
}
