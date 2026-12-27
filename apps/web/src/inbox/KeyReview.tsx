import type { OpOutput } from "@zack/core";
import { connectionName } from "@zack/core/connection-name";
import { fieldLimits } from "@zack/core/text-limits";
import { translator } from "@zack/i18n";
import { useState } from "react";
import { type Language, type Translate, useLanguage, useT } from "../i18n";
import { listNames, until } from "../keys/model";
import { op } from "../lib/api";
import { useMe } from "../shell/data";
import { useTaskActions } from "../tasks/actions";
import { taskId } from "../tasks/model";
import { toast } from "../ui/Toast";
import type { CardOption, Card as InboxCard } from "./contract";

type Request = OpOutput<"request.list">["requests"][number];
type Review = NonNullable<NonNullable<Request["approval"]>["review"]>;
type Card = NonNullable<Review["card"]>;

/** A grant's duration in whole days, hours or minutes: "15 minutes". */
export const minutesText = (minutes: number, language: Language) => {
  const t = translator(language);
  return minutes % 1440 === 0
    ? t("webInbox.days", { count: minutes / 1440 })
    : minutes % 60 === 0
      ? t("webInbox.hours", { count: minutes / 60 })
      : t("webInbox.minutes", { count: minutes });
};

type Item = Card["items"][number];
/** Where a key lives, in words: „orchard“, or someone's own keys. */
const collection = (item: Item, t: Translate) =>
  item.personal
    ? t("webInbox.keyCollectionPersonal", { person: item.owner.name })
    : t("webInbox.keyCollectionQuoted", { name: item.bundle });
/** The reference the server offers on the card: collection/NAME. */
const ref = (item: Item, key: string) => `${item.bundle}/${key}`;
/** Keys with their collection: "DATABASE_URL und STRIPE_KEY aus „orchard“". */
function fromCollections(
  items: { item: Item; keys: string[] }[],
  language: Language,
) {
  const t = translator(language);
  const parts = items.filter((p) => p.keys.length);
  return parts
    .map((p) =>
      t("webInbox.keysFrom", {
        keys: listNames(p.keys, language),
        collection: collection(p.item, t),
      }),
    )
    .join(t("webInbox.andSeparator"));
}

/**
 * Full: "Dein Agent @funke möchte DATABASE_URL und SPEECH_KEY aus „orchard“ 10 Minuten lang nutzen."
 * Short (card title, the chip already says whose agent and the line below says how long):
 * "@funke möchte 3 Schlüssel nutzen."
 */
export function keySentence(
  card: Card,
  stage: Review["stage"],
  me: string,
  language: Language,
  short = false,
) {
  const t = translator(language);
  const all = card.items.flatMap((i) => i.keys);
  const keys = short
    ? t("webInbox.keyCount", { count: all.length })
    : fromCollections(
        card.items.map((item) => ({ item, keys: item.keys })),
        language,
      );
  const time = minutesText(card.minutes, language);
  if (card.agent.kind !== "agent") {
    if (card.person.id === me)
      return short
        ? t("webInbox.keyYouWant", { keys })
        : t("webInbox.keyYouWantFor", { keys, time });
    return short
      ? t("webInbox.keyPersonWants", { person: card.person.name, keys })
      : t("webInbox.keyPersonWantsFor", {
          person: card.person.name,
          keys,
          time,
        });
  }
  if (short)
    return t("webInbox.keyAgentWants", { agent: card.agent.handle, keys });
  return stage === "person" || card.person.id === me
    ? t("webInbox.keyOwnAgentWantsFor", {
        agent: card.agent.handle,
        keys,
        time,
      })
    : t("webInbox.keyOtherAgentWantsFor", {
        agent: card.agent.handle,
        person: card.person.name,
        keys,
        time,
      });
}

function selectedOwners(card: Card, selected: string[]) {
  return new Map(
    card.items.flatMap((item) =>
      item.next &&
      item.keys.some(
        (key) => selected.includes(ref(item, key)) || selected.includes(key),
      )
        ? [[item.next.handle, item.next.name] as const]
        : [],
    ),
  );
}

/** A batch can include earlier decisions by other people. Only report keys
 * from this answer, with each collection's own next reviewer. */
export function keyConfirmation(
  items: Pick<
    OpOutput<"key.status">["items"][number],
    "state" | "selected" | "expiresAt"
  >[],
  card: Card,
  selected: string[],
  agent: string,
  language: Language,
) {
  const t = translator(language);
  const mine = items
    .map((item) => ({
      ...item,
      selected: item.selected.filter(
        (name) =>
          selected.includes(name) ||
          selected.includes(name.slice(name.lastIndexOf("/") + 1)),
      ),
    }))
    .filter((item) => item.selected.length);
  const ready = mine.filter((item) => item.state === "ready");
  const waiting = mine.filter(
    (item) => item.state === "owner" || item.state === "person",
  );
  const parts: string[] = [];
  if (ready.length) {
    const ends = ready.map((i) => i.expiresAt).filter(Boolean) as string[];
    const keys = listNames(
      ready.flatMap((i) => i.selected),
      language,
    );
    parts.push(
      ends.length
        ? t("webInbox.keyApprovedUntil", {
            keys,
            agent,
            time: until(ends.toSorted()[0], undefined, language),
          })
        : t("webInbox.keyApproved", { keys, agent }),
    );
  }
  for (const item of waiting) {
    const [person] = selectedOwners(card, item.selected).values();
    parts.push(
      t("webInbox.keyPassedOn", {
        keys: listNames(item.selected, language),
        person: person ?? t("webInbox.responsiblePerson"),
      }),
    );
  }
  return parts.join(" ") || t("webInbox.saved");
}

/**
 * When each key's time starts: at this approval for keys this person
 * decides alone, after the collection owner's for the others. `ticked`
 * limits it to the keys still chosen on the card (as collection/NAME, or a
 * bare name on cards from before collections).
 */
export function keyTiming(card: Card, language: Language, ticked?: string[]) {
  const t = translator(language);
  const time = minutesText(card.minutes, language);
  const chosen = (item: Item) =>
    ticked
      ? item.keys.filter(
          (k) => ticked.includes(ref(item, k)) || ticked.includes(k),
        )
      : item.keys;
  // Several collections on one card: say which key comes from where.
  const named = (parts: Item[]) =>
    card.items.length > 1
      ? fromCollections(
          parts.map((item) => ({ item, keys: chosen(item) })),
          language,
        )
      : listNames(parts.flatMap(chosen), language);
  const now = card.items.filter((i) => !i.next && chosen(i).length);
  const later = new Map<string, Item[]>();
  for (const i of card.items)
    if (i.next && chosen(i).length)
      later.set(i.next.name, [...(later.get(i.next.name) ?? []), i]);
  if (!later.size) return t("webInbox.appliesFor", { time });
  if (!now.length && later.size === 1) {
    const [name] = later.keys();
    return t("webInbox.appliesOwner", { time, name });
  }
  const count = now.flatMap(chosen).length;
  const parts = [
    ...(now.length
      ? [t("webInbox.appliesOnApproval", { count, keys: named(now) })]
      : []),
    ...[...later].map(([name, items]) =>
      t("webInbox.appliesAfter", { keys: named(items), name }),
    ),
  ];
  return t("webInbox.appliesSeparately", { time, parts: parts.join(", ") });
}

/** What the person decides on, in full: who decided before, which collection, which machine and task. */
const machineLabel = (
  t: Translate,
  language: Language,
  machine: string | null,
  installation?: boolean,
  named?: boolean,
) =>
  machine
    ? t(
        installation
          ? "keyExtensions.verifiedInstallation"
          : "keyExtensions.reportedMachine",
        { machine: connectionName(machine, language, named) },
      )
    : t("keyExtensions.anyMachine");

/** The heading over a collection's keys: "Sammlung orchard", or someone's own keys. */
const collectionHeading = (item: Item, t: Translate) =>
  item.personal
    ? t("webInbox.personalKeys", { person: item.owner.name })
    : t("webInbox.collection", { name: item.bundle });

function keyFacts(
  card: Card,
  t: Translate,
  language: Language,
  showKeys: boolean,
  keyFor: (num: number) => string,
) {
  const facts: { name: string; value: string }[] = [];
  if (card.vouched)
    facts.push({
      name: t("webInbox.alreadyDecided"),
      value: card.vouched.removed.length
        ? t("webInbox.vouchedRemoved", {
            person: card.person.name,
            keys: listNames(card.vouched.removed, language),
          })
        : t("webInbox.vouched", { person: card.person.name }),
    });
  // On selectable requests the checklist already shows the full names and purpose.
  if (showKeys)
    for (const item of card.items)
      facts.push({
        name: collectionHeading(item, t),
        value: `${listNames(item.keys, language)}${item.purpose && !item.personal ? ` · ${item.purpose}` : ""}`,
      });
  facts.push({
    name: t("keyExtensions.machine"),
    value: machineLabel(
      t,
      language,
      card.machine,
      card.installation,
      card.named,
    ),
  });
  if (card.task !== null)
    facts.push({ name: t("webInbox.task"), value: keyFor(card.task) });
  return facts;
}

/**
 * The checkboxes, one group per collection: "orchard" over DATABASE_URL and
 * STRIPE_KEY. The value is what the server offered (collection/NAME, or a
 * bare name on cards from before collections); the box shows the name.
 */
export function keyGroups(card: Card, offered: string[], language: Language) {
  const t = translator(language);
  const groups = card.items.map((item) => ({
    heading: collectionHeading(item, t),
    description: item.personal ? undefined : item.purpose || undefined,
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
      heading: t("webInbox.otherKeys"),
      description: undefined,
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
  keyFor = taskId,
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
  keyFor?: (num: number) => string;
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
  const owners = selectedOwners(card, values);
  const next = owners.size === 1 ? [...owners.values()][0] : undefined;
  const all = values.length === review.keys.length;
  const extension =
    card.installation &&
    card.items.every(({ prior }) => prior && !prior.differences.length);
  const targetMachine = machineLabel(
    t,
    language,
    card.machine,
    card.installation,
    card.named,
  );
  const priorLines = card.items.flatMap(({ bundle, prior }) =>
    prior
      ? [
          t("keyExtensions.prior", {
            collection: bundle,
            agent: prior.handle,
            machine: machineLabel(
              t,
              language,
              prior.machine,
              prior.installation,
              prior.named,
            ),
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
      ? keyTiming(card, language, values)
      : t("webInbox.noKeyChosen");
  const decide = async (input: Parameters<typeof answer>[0]) => {
    await answer(input);
    if (input.verdict === "no") {
      toast(t("webInbox.keyDeclined", { agent }));
      return;
    }
    const status = await op("key.status", { id: review.batch }).catch(
      () => null,
    );
    toast(
      status
        ? keyConfirmation(
            status.items,
            card,
            input.approvedKeys ?? [],
            agent,
            language,
          )
        : t("webInbox.saved"),
    );
  };
  // Keep the number keys stable. Clearing the last box must never turn 1 into Decline.
  const empty = !extension && values.length === 0;
  const approve: CardOption = {
    disabled: empty,
    label: empty
      ? t("webInbox.approve")
      : extension
        ? t("keyExtensions.extendButton")
        : all
          ? review.keys.length === 1
            ? t("webInbox.approve")
            : t("webInbox.approveAll")
          : t("webInbox.approveSome", {
              count: values.length,
              total: review.keys.length,
            }),
    hint: empty
      ? undefined
      : extension
        ? t("keyExtensions.expiryUnchanged")
        : next
          ? t("webInbox.thenPerson", { person: next })
          : minutesText(card.minutes, language),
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
    eyebrow: t("webInbox.keyRequest"),
    chip: "gold",
    title: keySentence(card, review.stage, me, language, true),
    why: t("webInbox.purpose", { reason: card.reason }),
    ask: [...priorLines, timing].join("\n"),
    facts: keyFacts(card, t, language, !!extension, keyFor),
    selection: extension
      ? undefined
      : {
          legend: t("webInbox.whichKeys"),
          choices: review.keys,
          values,
          groups: keyGroups(card, review.keys, language),
          recommended: null,
          toggle,
        },
    options: [
      approve,
      {
        label: t("webInbox.decline"),
        tone: "danger",
        swipe: "left",
        undo: "none",
        run: () => decide({ verdict: "no" }),
      },
    ],
    replies: [
      {
        label: t("webInbox.declineWithMessage"),
        placeholder: t("webInbox.messageTo", { agent }),
        note: t("webInbox.messageNote", { agent }),
        maxLength: fieldLimits.requestReply,
        undo: "none",
        run: (note) => decide({ verdict: "no", reply: note }),
      },
    ],
  };
}

/** Whether a request is a key request that waits for this person's decision. */
export const waitingKeyReview = (row: Request, me: string) =>
  !!row.approval?.review?.card &&
  row.asksYou &&
  row.ownerId === me &&
  row.state === "pending";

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
      keyFor: (num) =>
        (num === row.task ? row.taskKey : undefined) ?? taskId(num),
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
