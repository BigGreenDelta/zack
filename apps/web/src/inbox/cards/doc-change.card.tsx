import { useNavigate } from "@tanstack/react-router";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * An agent changed a wiki page and named its source: the change is already
 * applied. The page's owner reads who, which page, which source and what
 * changed, and takes it back in one step if it is wrong. A fact the source
 * check found unsupported comes the same way, without a change to take back.
 * It sits in the Notiert list (inbox-cards.ts). All German text of this card
 * is in this file.
 */

const text = {
  eyebrow: "Wiki",
  fallbackTitle: "Ein Agent hat eine Seite geändert",
  fine: "Passt",
  read: "Gelesen",
  revert: "Zurücknehmen",
  undoFine: "Gelesen",
  undoRevert: "Zurückgenommen",
  source: (source: string) => `Quelle: ${source}`,
  fields: (fields: string[]) =>
    `Geändert: ${fields.map((field) => fieldName[field] ?? field).join(", ")}`,
  before: "Vorher",
  after: "Jetzt",
  quote: "Laut Quelle",
  flag: "Nicht belegt",
};

const fieldName: Record<string, string> = {
  title: "Titel",
  standMd: "Stand",
  standSources: "Belege",
  agentNotes: "Notizen für Agenten",
  bodyMd: "Text",
  kind: "Art",
  playbook: "Playbook",
};

type ChangeMeta = {
  doc?: string;
  source?: string;
  fields?: string[];
  eventId?: string | null;
  before?: string | null;
  after?: string | null;
  quote?: string;
  flag?: string;
};

function meta(item: InboxItem): ChangeMeta {
  return (item.meta ?? {}) as ChangeMeta;
}

function groupKey(item: InboxItem) {
  return item.kind === "doc_change" ? item.card : null;
}

function Detail({ change }: { change: ChangeMeta }) {
  return (
    <div className="flex flex-col gap-3 text-[14px] leading-snug">
      {change.flag && (
        <p>
          <span className="text-meta text-text-2">{text.flag}: </span>
          {change.flag}
        </p>
      )}
      {change.before !== undefined && (
        <div>
          <div className="text-meta text-text-2">{text.before}</div>
          <p className="whitespace-pre-wrap text-text-2">
            {change.before || "–"}
          </p>
        </div>
      )}
      {change.after !== undefined && (
        <div>
          <div className="text-meta text-text-2">{text.after}</div>
          <p className="whitespace-pre-wrap">{change.after || "–"}</p>
        </div>
      )}
      {change.quote && (
        <blockquote className="border-l-2 border-line pl-3 text-text-2">
          <span className="text-meta">{text.quote}: </span>„{change.quote}“
        </blockquote>
      )}
    </div>
  );
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  const navigate = useNavigate();
  return items
    .filter((item) => item.kind === "doc_change")
    .map((item) => {
      const change = meta(item);
      const body = [
        change.source ? text.source(change.source) : null,
        change.fields?.length ? text.fields(change.fields) : null,
      ]
        .filter(Boolean)
        .join(" · ");
      const eventId = change.eventId;
      return {
        key: item.card,
        type: "doc_change",
        at: item.createdAt,
        eyebrow: text.eyebrow,
        title: item.title ?? text.fallbackTitle,
        body: body || undefined,
        detail: <Detail change={change} />,
        open: change.doc
          ? () =>
              void navigate({
                to: "/wiki/$slug",
                params: { slug: change.doc as string },
              })
          : undefined,
        options: [
          {
            label: eventId ? text.fine : text.read,
            swipe: "right" as const,
            run: () =>
              actions.run({
                name: "inbox.clear",
                input: { id: item.id, action: "read" },
                undoLabel: text.undoFine,
              }),
          },
          ...(eventId
            ? [
                {
                  label: text.revert,
                  swipe: "left" as const,
                  tone: "danger" as const,
                  run: () =>
                    actions.run({
                      name: "history.revert",
                      input: { id: eventId },
                      chain: [
                        {
                          name: "inbox.clear",
                          input: { id: item.id, action: "reverted" },
                        },
                      ],
                      undoLabel: text.undoRevert,
                    }),
                },
              ]
            : []),
        ],
        items: [item],
      };
    });
}

export const cardType: CardType = { id: "doc_change", groupKey, useCards };
