import { useQueries } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { opQuery } from "../../lib/api";
import { useTaskActions } from "../../tasks/actions";
import { Input, Textarea } from "../../ui/Input";
import type { Card, CardOption, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * A meeting: one card however many proposals it carries. The proposals live
 * on the meeting entry (meeting.get), never as one draft task each; the card
 * accepts all of yours, discards all of yours, or lets you decide each one
 * in place. When Zack asks first (external guests, private) the card asks
 * whether to read the meeting at all. A meeting with nothing left for you
 * and a briefing are records (inbox-cards.ts decides). Accepting publishes:
 * for a confidential meeting the card says so, and the details let you word
 * each task and note before the team sees it. All German text of this card
 * is in this file.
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
  ask: "Alle annehmen oder einzeln entscheiden?",
  askRestricted:
    "Vertraulich: Was du annimmst, sieht das Team. Text in den Details anpassen?",
  wordTitle: "Titel für das Team",
  wordBody: "Text für das Team",
  wordNote: "Notiz für das Team",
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
  kind: {
    task: "Aufgabe",
    update: "Zu einer Aufgabe",
    decision: "Entscheidung",
  },
  accept: "Annehmen",
  discard: "Verwerfen",
  undo: {
    accepted: (count: number) =>
      count === 1 ? "Vorschlag angenommen" : `${count} Vorschläge angenommen`,
    discarded: (count: number) =>
      count === 1 ? "Vorschlag verworfen" : `${count} Vorschläge verworfen`,
    read: "Wird ausgewertet",
    skipped: "Nicht ausgewertet",
    seen: "Gesehen",
  },
};

const day = new Intl.DateTimeFormat("de-DE", {
  weekday: "long",
  day: "numeric",
  month: "numeric",
  timeZone: "Europe/Berlin",
});
const PREVIEW = 3;

type Wording = { title?: string; body?: string | null };
/**
 * Your wording for proposals of a confidential meeting, kept while the card
 * is open, so "Alle annehmen" sends what you wrote in the details.
 */
const wordings = new Map<string, Wording>();
const wordingFor = (ids: string[]) =>
  ids.flatMap((id) => {
    const own = wordings.get(id);
    return own ? [{ id, ...own }] : [];
  });

type Proposal = {
  id: string;
  kind: "task" | "update" | "decision";
  proposed: { title: string; body: string | null; note?: string | null };
};

/** Title and text of a confidential meeting's task or note, editable in place. */
function WordingFields({ proposal }: { proposal: Proposal }) {
  const own = wordings.get(proposal.id);
  const [title, setTitle] = useState(own?.title ?? proposal.proposed.title);
  const [body, setBody] = useState(
    own?.body ??
      (proposal.kind === "update"
        ? (proposal.proposed.note ?? "")
        : (proposal.proposed.body ?? "")),
  );
  const save = (next: Wording) =>
    wordings.set(proposal.id, { ...wordings.get(proposal.id), ...next });
  if (proposal.kind === "decision") return null;
  return (
    <span className="flex basis-full flex-col gap-1.5 pb-2">
      {proposal.kind === "task" && (
        <Input
          aria-label={text.wordTitle}
          value={title}
          maxLength={200}
          onChange={(event) => {
            setTitle(event.target.value);
            save({ title: event.target.value.trim() || undefined });
          }}
        />
      )}
      <Textarea
        aria-label={proposal.kind === "task" ? text.wordBody : text.wordNote}
        value={body}
        maxLength={4000}
        onChange={(event) => {
          setBody(event.target.value);
          save({ body: event.target.value.trim() || null });
        }}
      />
    </span>
  );
}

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
          undoLabel: text.undo.seen,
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
      const decide = (read: boolean) =>
        actions.run({
          name: read ? "meeting.accept" : "meeting.discard",
          input: { id },
          undoLabel: read ? text.undo.read : text.undo.skipped,
        });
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
    const restricted = !!data?.restricted;
    // Without proposal ids the server takes all open proposals that are yours.
    const decideAll = (accept: boolean) => {
      const wording = restricted ? wordingFor(mine.map((row) => row.id)) : [];
      return accept
        ? actions.run({
            name: "meeting.accept",
            input: { id, ...(wording.length ? { wording } : {}) },
            undoLabel: text.undo.accepted(count),
          })
        : actions.run({
            name: "meeting.discard",
            input: { id },
            undoLabel: text.undo.discarded(count),
          });
    };
    const decideOne = (proposal: string, accept: boolean) => {
      const wording = restricted ? wordingFor([proposal]) : [];
      return accept
        ? actions.run({
            name: "meeting.accept",
            input: {
              id,
              proposals: [proposal],
              ...(wording.length ? { wording } : {}),
            },
            undoLabel: text.undo.accepted(1),
          })
        : actions.run({
            name: "meeting.discard",
            input: { id, proposals: [proposal] },
            undoLabel: text.undo.discarded(1),
          });
    };

    const detail = (
      <ul key={key} className="grid">
        {mine.map((proposal) => (
          <li
            key={proposal.id}
            className="flex min-h-11 flex-wrap items-center gap-x-2 border-t border-line/60 first:border-t-0"
          >
            <span className="min-w-0 flex-1 basis-52 py-1.5">
              <span className="block text-[15px] leading-5 text-text">
                {proposal.proposed.title}
              </span>
              <span className="block truncate text-meta text-text-2">
                {[
                  text.kind[proposal.kind],
                  proposal.proposed.assignee &&
                    `@${proposal.proposed.assignee}`,
                  proposal.proposed.project,
                  proposal.proposed.dueOn,
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </span>
            </span>
            {restricted && <WordingFields proposal={proposal} />}
            {/* On a phone the two buttons wrap under the proposal. */}
            <span className="ml-auto flex shrink-0">
              <button
                type="button"
                className="press min-h-9 shrink-0 rounded-control px-2 text-meta font-semibold text-strom outline-none focus-visible:outline-2 focus-visible:outline-strom"
                onClick={() => void decideOne(proposal.id, true)}
              >
                {text.accept}
              </button>
              <button
                type="button"
                className="press min-h-9 shrink-0 rounded-control px-2 text-meta font-semibold text-text-2 outline-none focus-visible:outline-2 focus-visible:outline-strom"
                onClick={() => void decideOne(proposal.id, false)}
              >
                {text.discard}
              </button>
            </span>
          </li>
        ))}
      </ul>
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
      ask: restricted ? text.askRestricted : text.ask,
      project: data?.project?.slug,
      open,
      options: [
        {
          label: text.all,
          hint: text.count(count),
          tone: "primary",
          swipe: "right",
          run: () => decideAll(true),
        },
        {
          label: text.discardAll,
          hint: text.count(count),
          tone: "danger",
          swipe: "left",
          arm: true,
          run: () => decideAll(false),
        },
      ],
      detail,
      items: rows,
    };
  });
}

export const cardType: CardType = { id: "meeting", groupKey, useCards };
