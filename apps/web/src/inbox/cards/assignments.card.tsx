import { firstDue, isAssignmentsCard } from "@zack/core/inbox-cards";
import { useState } from "react";
import { useLanguage, useT } from "../../i18n";
import { useActors } from "../../shell/data";
import { useTaskActions } from "../../tasks/actions";
import { dueLabel, isoDate } from "../../tasks/model";
import type { Card, CardOption, CardType } from "../contract";
import type { InboxItem } from "../model";
import { PickList } from "../PickList";

/**
 * The tasks one sender put on this person's list, as one card. They are open
 * and planned already; accepting takes note of them, for all in one step or
 * for the ticked ones. A ticked one can be handed back alone, and each opens
 * from its row. Which rows belong together is the server's `card` key
 * (`groupBursts` in packages/core/src/inbox-cards.ts); a single assignment
 * stays the task card's.
 */

const PREVIEW = 3;

function groupKey(item: InboxItem) {
  return isAssignmentsCard(item.card) ? item.card : null;
}

function useCards(items: InboxItem[]): Card[] {
  const t = useT();
  const language = useLanguage();
  const actions = useTaskActions();
  const actors = useActors();
  const today = isoDate(new Date());
  // The ticked tasks of each sender's card, by row id.
  const [picked, setPicked] = useState<Record<string, string[]>>({});

  const groups = new Map<string, InboxItem[]>();
  for (const item of items) {
    const key = groupKey(item);
    if (key) groups.set(key, [...(groups.get(key) ?? []), item]);
  }
  return [...groups].map(([key, group]) => {
    const rows = group.toSorted((a, b) =>
      a.createdAt < b.createdAt ? -1 : a.createdAt > b.createdAt ? 1 : 0,
    );
    const [first] = rows;
    const handle = first.from ?? "";
    const sender = actors.byHandle.get(handle);
    const who = sender?.kind === "human" ? sender.name : `@${handle}`;
    const pick = (ids: string[]) =>
      setPicked((all) => ({ ...all, [key]: ids }));
    const ticked = new Set(picked[key] ?? []);
    const chosen = rows.filter((row) => ticked.has(row.id));
    /** For each of them what "Accept" does on its own card, undone in one step. */
    const accept = (part: InboxItem[]) => {
      const [lead, ...others] = part;
      return actions.run({
        name: "inbox.clear",
        input: { id: lead.id, action: "accepted" },
        chain: [
          ...part
            .filter((row) => row.status === "backlog")
            .map((row) => ({
              name: "task.approve" as const,
              input: { id: row.task as number },
            })),
          ...others.map((row) => ({
            name: "inbox.clear" as const,
            input: { id: row.id, action: "accepted" },
          })),
        ],
        undoLabel: t("webInbox.assignmentsAccepted", { count: part.length }),
      });
    };
    const handBack = (part: InboxItem[]) => {
      const [lead, ...others] = part;
      return actions.run({
        name: "task.decline",
        input: { id: lead.task as number },
        chain: others.map((row) => ({
          name: "task.decline" as const,
          input: { id: row.task as number },
        })),
        undoLabel: t("webInbox.assignmentsHandedBack", { count: part.length }),
      });
    };

    const options: CardOption[] = chosen.length
      ? [
          {
            label: t("webInbox.assignmentsAccept", { count: chosen.length }),
            hint:
              chosen.length < rows.length
                ? t("webInbox.restStays")
                : // Work due later goes on its own day.
                  chosen.some((row) => row.dueOn && row.dueOn > today)
                  ? undefined
                  : t("dates.today"),
            tone: "primary",
            swipe: "right",
            rows: chosen,
            run: () => accept(chosen),
          },
          {
            label: t("webInbox.assignmentsHandBack", { count: chosen.length }),
            hint: t("webInbox.optionToSender"),
            swipe: "left",
            arm: true,
            rows: chosen,
            run: () => handBack(chosen),
          },
          {
            label: t("webInbox.clearSelection"),
            step: true,
            run: async () => pick([]),
          },
        ]
      : [
          {
            label: t("webInbox.assignmentsAcceptAll"),
            hint: t("webInbox.tasks", { count: rows.length }),
            tone: "primary",
            swipe: "right",
            run: () => accept(rows),
          },
        ];

    return {
      key,
      type: "assignments",
      at: first.createdAt,
      due: firstDue(rows),
      eyebrow: t("webInbox.eyebrowAssigned"),
      from: {
        handle,
        kind: sender?.kind ?? first.fromKind ?? null,
        viaAgent: first.assignmentAgent,
      },
      title: t("webInbox.assignments", { count: rows.length, who }),
      why: t("webInbox.whyAssignments", { who }),
      body: [
        ...rows.slice(0, PREVIEW).map((row) => `• ${row.title}`),
        rows.length > PREVIEW
          ? t("webInbox.andMore", { count: rows.length - PREVIEW })
          : null,
      ]
        .filter(Boolean)
        .join("\n"),
      ask: chosen.length
        ? t("webInbox.burstPicked", {
            count: chosen.length,
            rest: rows.length - chosen.length,
          })
        : t("webInbox.askAssignments"),
      options,
      detail: (
        <PickList
          key={key}
          rows={rows}
          ticked={ticked}
          hint={t("webInbox.assignmentsHint")}
          sub={(row) =>
            [
              row.project,
              row.dueOn
                ? t("webInbox.due", {
                    due: dueLabel(row.dueOn, undefined, language),
                  })
                : null,
              row.stand?.next,
            ]
              .filter(Boolean)
              .join(" · ")
          }
          onPick={pick}
        />
      ),
      items: rows,
    } satisfies Card;
  });
}

export const cardType: CardType = { id: "assignments", groupKey, useCards };
