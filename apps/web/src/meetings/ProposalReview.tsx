import type { OpInput, OpOutput } from "@zack/core";
import { useState } from "react";
import { Button } from "../ui/Button";
import { Input, Textarea } from "../ui/Input";

/**
 * The one place a meeting's proposals are reviewed, on the Inbox card and on
 * the meeting page alike: what Zack read, the quote it rests on, and the
 * wording the team will see, editable before anything is accepted. Every
 * decision sends exactly the proposals shown, with the wording as shown
 * (`decision`). Accepting is the only way a meeting's content leaves it.
 */

export type MeetingProposal = OpOutput<"meeting.get">["proposals"][number];

const text = {
  kind: {
    task: "Aufgabe",
    update: "Notiz zu einer Aufgabe",
    decision: "Entscheidung",
  },
  title: "Titel für das Team",
  body: "Text für das Team",
  note: "Notiz für das Team",
  decision: "Entscheidung, wie das Team sie liest",
  accept: "Annehmen",
  discard: "Verwerfen",
  acceptAll: "Alle annehmen",
  discardAll: "Alle verwerfen",
};

const dayOf = (date: string) =>
  new Date(`${date}T12:00:00Z`).toLocaleDateString("de-DE", {
    day: "numeric",
    month: "numeric",
    year: "numeric",
    timeZone: "Europe/Berlin",
  });

/** What the person typed, kept while the card or page is open. */
const drafts = new Map<string, { title?: string; body?: string }>();

const shownBody = (proposal: MeetingProposal) =>
  proposal.kind === "update"
    ? (proposal.proposed.note ?? "")
    : (proposal.proposed.body ?? "");

/**
 * The input for meeting.accept or meeting.discard: exactly these proposals,
 * and, for accepting, every field the person changed. A cleared title or
 * note is sent as cleared, so the server says why it cannot take it instead
 * of quietly using the generated text.
 */
export function decision(
  id: string,
  proposals: MeetingProposal[],
): OpInput<"meeting.accept"> {
  const wording: NonNullable<OpInput<"meeting.accept">["wording"]> = [];
  for (const proposal of proposals) {
    const own = drafts.get(proposal.id);
    if (!own) continue;
    const entry: (typeof wording)[number] = { id: proposal.id };
    if (own.title !== undefined && own.title !== proposal.proposed.title)
      entry.title = own.title.trim();
    if (
      proposal.kind !== "decision" &&
      own.body !== undefined &&
      own.body !== shownBody(proposal)
    )
      entry.body = own.body.trim() || (proposal.kind === "task" ? null : "");
    if (entry.title !== undefined || entry.body !== undefined)
      wording.push(entry);
  }
  return {
    id,
    proposals: proposals.map((proposal) => proposal.id),
    ...(wording.length ? { wording } : {}),
  };
}

/** Forgets typed wording once its proposals are decided. */
export function forget(proposals: MeetingProposal[]) {
  for (const proposal of proposals) drafts.delete(proposal.id);
}

function Wording({
  proposal,
  disabled,
}: {
  proposal: MeetingProposal;
  disabled?: boolean;
}) {
  const own = drafts.get(proposal.id);
  const [title, setTitle] = useState(own?.title ?? proposal.proposed.title);
  const [body, setBody] = useState(own?.body ?? shownBody(proposal));
  const save = (next: { title?: string; body?: string }) =>
    drafts.set(proposal.id, { ...drafts.get(proposal.id), ...next });
  return (
    <span className="flex flex-col gap-1.5">
      {proposal.kind !== "update" && (
        <Input
          aria-label={proposal.kind === "task" ? text.title : text.decision}
          value={title}
          disabled={disabled}
          onChange={(event) => {
            setTitle(event.target.value);
            save({ title: event.target.value });
          }}
        />
      )}
      {proposal.kind !== "decision" && (
        <Textarea
          aria-label={proposal.kind === "task" ? text.body : text.note}
          value={body}
          disabled={disabled}
          onChange={(event) => {
            setBody(event.target.value);
            save({ body: event.target.value });
          }}
        />
      )}
    </span>
  );
}

export function ProposalReview({
  proposals,
  busy,
  onDecide,
  bulk = true,
}: {
  proposals: MeetingProposal[];
  busy?: boolean;
  /** Absent: shown to someone who reads the meeting but does not own it. */
  onDecide?: (accept: boolean, shown: MeetingProposal[]) => void;
  /** "Alle annehmen" and "Alle verwerfen" under the list (the card has its own). */
  bulk?: boolean;
}) {
  return (
    <div className="flex flex-col gap-2">
      <ul className="flex flex-col divide-y divide-line">
        {proposals.map((proposal) => {
          const { proposed } = proposal;
          const details = [
            proposal.kind === "update" && proposed.task
              ? `Z-${proposed.task}`
              : null,
            proposed.assignee ? `@${proposed.assignee}` : null,
            proposed.project,
            proposed.dueOn ? `bis ${proposed.dueOn}` : null,
            // The Verlauf dates the decision to this day.
            "decidedOn" in proposed && proposed.decidedOn
              ? `entschieden am ${dayOf(proposed.decidedOn)}`
              : null,
          ].filter(Boolean);
          return (
            <li key={proposal.id} className="flex flex-col gap-2 py-3">
              <span className="text-eyebrow font-semibold text-text-3">
                {text.kind[proposal.kind]}
                {details.length ? ` · ${details.join(" · ")}` : ""}
              </span>
              {onDecide ? (
                <Wording proposal={proposal} disabled={busy} />
              ) : (
                <span className="text-body break-words text-text">
                  {proposed.title}
                </span>
              )}
              {proposal.kind === "update" && !onDecide && proposed.note && (
                <span className="text-[14px] leading-5 break-words text-text-2">
                  {proposed.note}
                </span>
              )}
              <q className="text-[14px] leading-5 break-words text-text-2">
                {proposal.evidence.quote}
              </q>
              {onDecide && (
                <span className="flex justify-end gap-2">
                  <Button
                    variant="ghost"
                    disabled={busy}
                    onClick={() => onDecide(false, [proposal])}
                  >
                    {text.discard}
                  </Button>
                  <Button
                    variant="primary"
                    disabled={busy}
                    onClick={() => onDecide(true, [proposal])}
                  >
                    {text.accept}
                  </Button>
                </span>
              )}
            </li>
          );
        })}
      </ul>
      {onDecide && bulk && proposals.length > 1 && (
        <span className="flex justify-end gap-2 pb-1">
          <Button
            variant="ghost"
            disabled={busy}
            onClick={() => onDecide(false, proposals)}
          >
            {text.discardAll}
          </Button>
          <Button
            variant="primary"
            disabled={busy}
            onClick={() => onDecide(true, proposals)}
          >
            {text.acceptAll}
          </Button>
        </span>
      )}
    </div>
  );
}
