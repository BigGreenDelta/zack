import { useQueries } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { opQuery } from "../../lib/api";
import {
  decision,
  forget,
  type MeetingProposal,
  ProposalReview,
} from "../../meetings/ProposalReview";
import { useTaskActions } from "../../tasks/actions";
import { toast } from "../../ui/Toast";
import type { Card, CardOption, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * A meeting: one card for its owner however many proposals it carries. The
 * proposals live on the meeting entry (meeting.get), never as one draft task
 * each; the card accepts or discards exactly the proposals it shows, or lets
 * you word and decide each one in the details (ProposalReview, the same as
 * on the meeting page). When Zack asks first (external guests, private) the
 * card asks whether to read the meeting at all. A meeting with nothing left
 * and a briefing are records (inbox-cards.ts decides). Accepting publishes,
 * so it is never undone from here: the meeting page and the task are where
 * to change it after. All German text of this card is in this file.
 */

const text = {
  eyebrow: "Meeting",
  late: "Nachtrag",
  briefing: "Briefing",
  title: (count: number, meeting: string) =>
    count === 1
      ? `1 Vorschlag aus „${meeting}“`
      : `${count} Vorschläge aus „${meeting}“`,
  settled: (meeting: string) => `„${meeting}“: nichts mehr offen`,
  // The day already ends with a full stop ("Mittwoch, 9.12.").
  from: (day: string) => `Meeting vom ${day}`,
  more: (count: number) => `… und ${count} weitere`,
  ask: "Was du annimmst, sieht das Team. Alle annehmen oder in den Details anpassen?",
  askExternal: "Externe waren dabei. Auswerten?",
  askPrivate: "Als privat markiert. Auswerten?",
  all: "Alle annehmen",
  discardAll: "Alle verwerfen",
  count: (count: number) =>
    count === 1 ? "1 Vorschlag" : `${count} Vorschläge`,
  read: "Auswerten",
  skip: "Verwerfen",
  skipHint: "Text wird gelöscht",
  seen: "Gesehen",
  done: {
    accepted: (count: number) =>
      count === 1 ? "Vorschlag angenommen." : `${count} Vorschläge angenommen.`,
    discarded: (count: number) =>
      count === 1 ? "Vorschlag verworfen." : `${count} Vorschläge verworfen.`,
    read: "Wird ausgewertet.",
    skipped: "Nicht ausgewertet, Text gelöscht.",
  },
  undoSeen: "Gesehen",
};

const day = new Intl.DateTimeFormat("de-DE", {
  weekday: "long",
  day: "numeric",
  month: "numeric",
  timeZone: "Europe/Berlin",
});
const PREVIEW = 3;

function groupKey(item: InboxItem) {
  return (item.kind === "meeting" && item.meetingId) || item.kind === "briefing"
    ? item.card
    : null;
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  const navigate = useNavigate();
  const groups = new Map<string, InboxItem[]>();
  for (const item of items) {
    const key = groupKey(item);
    if (key) groups.set(key, [...(groups.get(key) ?? []), item]);
  }
  const meetingIds = [
    ...new Set(
      [...groups.values()].flatMap(([row]) =>
        row.kind === "meeting" && row.meetingId ? [row.meetingId] : [],
      ),
    ),
  ];
  const meetings = useQueries({
    queries: meetingIds.map((id) => opQuery("meeting.get", { id })),
  });

  return [...groups].map(([key, rows]): Card => {
    const [first] = rows;
    const seen: CardOption = {
      label: text.seen,
      swipe: "right",
      run: () =>
        actions.run({
          name: "inbox.clear",
          input: { id: first.id, action: "seen" },
          chain: rows.slice(1).map((row) => ({
            name: "inbox.clear" as const,
            input: { id: row.id, action: "seen" },
          })),
          undoLabel: text.undoSeen,
        }),
    };
    if (first.kind === "briefing" || !first.meetingId)
      return {
        key,
        type: "meeting",
        at: first.createdAt,
        eyebrow: text.briefing,
        title: first.title ?? text.briefing,
        open: first.calendarEventId
          ? () =>
              void navigate({
                to: "/meetings/briefing/$id",
                params: { id: first.calendarEventId as string },
              })
          : undefined,
        options: [seen],
        items: rows,
      };
    const id = first.meetingId;
    const data = meetings[meetingIds.indexOf(id)]?.data;
    const name = data?.title ?? first.title ?? text.eyebrow;
    const open = () => void navigate({ to: "/meetings/$id", params: { id } });
    const late = rows.some((row) => row.title?.startsWith(text.late));
    const why = data
      ? text.from(day.format(new Date(data.startedAt)))
      : undefined;

    if (first.meetingState === "asking") {
      // An explicit answer: a stale button on a meeting that moved on is refused.
      const decide = (read: boolean) =>
        (read
          ? actions.run({ name: "meeting.accept", input: { id, read: true } })
          : actions.run({ name: "meeting.discard", input: { id, skip: true } })
        ).then(() => toast(read ? text.done.read : text.done.skipped));
      return {
        key,
        type: "meeting",
        at: first.createdAt,
        eyebrow: text.eyebrow,
        why,
        title: name,
        ask: data?.external ? text.askExternal : text.askPrivate,
        project: data?.project?.slug,
        open,
        options: [
          {
            label: text.read,
            tone: "primary",
            swipe: "right",
            run: () => decide(true),
          },
          {
            label: text.skip,
            hint: text.skipHint,
            tone: "danger",
            swipe: "left",
            arm: true,
            run: () => decide(false),
          },
        ],
        items: rows,
      };
    }

    const mine = (data?.proposals ?? []).filter(
      (proposal) => proposal.yours && proposal.state === "open",
    );
    const count = data ? mine.length : (first.meetingProposals ?? 0);
    if (!count)
      return {
        key,
        type: "meeting",
        at: first.createdAt,
        eyebrow: late ? text.late : text.eyebrow,
        why,
        title: text.settled(name),
        project: data?.project?.slug,
        open,
        options: [seen],
        items: rows,
      };
    // Exactly the proposals shown, with the wording as shown; no undo.
    const decide = (accept: boolean, shown: MeetingProposal[]) =>
      (accept
        ? actions.run({ name: "meeting.accept", input: decision(id, shown) })
        : actions.run({
            name: "meeting.discard",
            input: { id, proposals: shown.map((row) => row.id) },
          })
      ).then(() => {
        forget(shown);
        toast(
          accept
            ? text.done.accepted(shown.length)
            : text.done.discarded(shown.length),
        );
      });

    const detail = (
      <ProposalReview
        key={key}
        proposals={mine}
        bulk={false}
        onDecide={(accept, shown) => void decide(accept, shown)}
      />
    );

    return {
      key,
      type: "meeting",
      at: first.createdAt,
      eyebrow: late ? text.late : text.eyebrow,
      why,
      title: text.title(count, name),
      body: [
        ...mine
          .slice(0, PREVIEW)
          .map((proposal) => `• ${proposal.proposed.title}`),
        mine.length > PREVIEW ? text.more(mine.length - PREVIEW) : null,
      ]
        .filter(Boolean)
        .join("\n"),
      ask: text.ask,
      project: data?.project?.slug,
      open,
      // Until the meeting is loaded there is nothing shown to decide on.
      options: !mine.length
        ? []
        : [
            {
              label: text.all,
              hint: text.count(count),
              tone: "primary",
              swipe: "right",
              run: () => decide(true, mine),
            },
            {
              label: text.discardAll,
              hint: text.count(count),
              tone: "danger",
              swipe: "left",
              arm: true,
              run: () => decide(false, mine),
            },
          ],
      detail,
      items: rows,
    };
  });
}

export const cardType: CardType = { id: "meeting", groupKey, useCards };
