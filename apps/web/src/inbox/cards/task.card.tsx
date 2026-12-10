import { useNavigate } from "@tanstack/react-router";
import type { OpInput } from "@zack/core";
import { isBurstCard } from "@zack/core/inbox-cards";
import { useState } from "react";
import { useT } from "../../i18n";
import { ideaId } from "../../ideas/model";
import { inputLimit } from "../../lib/limits";
import { useActors, useMe } from "../../shell/data";
import { useOpenTask } from "../../shell/shell-state";
import { useTaskActions } from "../../tasks/actions";
import { daysLeft, dueLabel, taskId, timeAgo } from "../../tasks/model";
import { isRecord } from "../classify";
import type { Card, CardEnv, CardOption, CardType } from "../contract";
import type { InboxItem, InboxKind } from "../model";
import { TaskDetail } from "../TaskDetail";
import { useSelection } from "../useSelection";

/**
 * Cards about a task, an idea or a portfolio proposal: new for you, a
 * question on a task, a draft, a review, an expiring backlog task, a
 * suggested change, a mention, and the idea kinds. One card per task:
 * several unread rows about the same task become one card, shown as its most
 * important kind. Suggestions and mentions are each about their own comment.
 *
 * All German text of these cards is in this file.
 */

const text = {
  eyebrow: {
    assigned: "Neu für dich",
    answer: "Frage an dich",
    draft: "Entwurf",
    approval: "Freigabe",
    expiry: "Backlog",
    suggestion: "Vorschlag",
    mention: "Erwähnung",
    experiment_due: "Experiment",
    idea_revisit: "Geparkte Idee",
    idea_draft: "Ideen-Vorschlag",
    idea_suggestion: "Ideen-Vorschlag",
    proof: "Erfolgsvorschlag",
  },
  ask: {
    assigned: "Übernimmst du das?",
    draft: "Auf deinen Plan setzen?",
    note: "Festschreiben oder verwerfen",
    placed: "Auf deiner Liste",
    approval: "Als fertig gemeldet. Freigeben?",
    suggestion: "Änderung übernehmen?",
    proof: "Als Erfolg festhalten?",
    mention: "Hat dich erwähnt.",
    experiment_due: "Experiment auswerten",
    idea_revisit: "Wieder ansehen?",
    idea_draft: "Idee auf die Wand übernehmen?",
    idea_draft_source: "Idee aus Transkript übernehmen?",
    idea_suggestion: "Änderung an der Idee übernehmen?",
    question: "Welche Option?",
  },
  harvest: (count: number) =>
    count === 1
      ? "1 Vorschlag aus der Ernte"
      : `${count} Vorschläge aus der Ernte`,
  why: {
    draft: (who: string) => `${who} schlägt dir diese Aufgabe vor.`,
    note: (who: string) =>
      `${who} hat das für die eigene Arbeit notiert. Nichts wartet auf dich.`,
    assigned: (who: string) => `${who} hat dir diese Aufgabe gegeben.`,
    // An agent put work on its own person's list: nothing waits for them.
    placed: (who: string) =>
      `${who} hat das für dich angelegt. Nichts wartet auf dich.`,
    answer: (who: string) => `${who} wartet auf deine Antwort.`,
    approval: (who: string) => `${who} meldet das als fertig.`,
    expiry: "Liegt im Backlog und läuft ab, wenn du nichts tust.",
    suggestion: (who: string) => `${who} schlägt eine Änderung vor.`,
    mention: (who: string) =>
      `${who} hat dich erwähnt. Nichts wartet auf dich.`,
    experiment_due: "Das Experiment ist fällig.",
    idea_revisit: "Du wolltest diese Idee wieder ansehen.",
    idea_draft: (who: string) => `${who} schlägt eine neue Idee vor.`,
    idea_suggestion: (who: string) =>
      `${who} schlägt eine Änderung an der Idee vor.`,
    proof: (who: string) => `${who} schlägt vor, das als Erfolg festzuhalten.`,
  },
  expiry: (left: number | null) =>
    left === null
      ? "Noch relevant?"
      : left === 0
        ? "Abgelaufen. Noch relevant?"
        : `Läuft in ${left} ${left === 1 ? "Tag" : "Tagen"} ab. Noch relevant?`,
  option: {
    accept: ["Annehmen", "Heute"],
    seen: ["Gesehen", "Bleibt, wie es ist"],
    backlog: ["Backlog", "für später"],
    pass: ["Weitergeben …", undefined],
    decline: ["Zurückgeben", "an Absender"],
    approve: ["Auf den Plan setzen", "Startet nichts"],
    keep: ["Festschreiben", "Bleibt als Eintrag"],
    approveDone: ["Abnehmen", "Wird erledigt"],
    reject: ["Verwerfen", undefined],
    giveBack: ["Zurückgeben", undefined],
    extend: ["Verlängern", "7 Tage"],
    trash: ["Weg damit", undefined],
    apply: ["Übernehmen", undefined],
    open: ["Öffnen", undefined],
    read: ["Gelesen", undefined],
    evaluate: ["Auswerten", undefined],
    done: ["Erledigt", undefined],
    reopen: ["Wieder öffnen", undefined],
    keepParked: ["Weiter parken", undefined],
    adopt: ["Übernehmen", "Funke"],
  },
  undo: {
    answered: "Beantwortet",
    passed: (to: string | null) =>
      to ? `Weitergegeben an @${to}` : "Zuweisung entfernt",
    today: "In Heute",
    accepted: "Angenommen",
    seen: "Gesehen",
    backlog: "In den Backlog",
    later: "Später",
    declined: "Zurückgegeben",
    trashed: "Weg damit",
    approved: "Freigegeben",
    rejected: "Verworfen",
    extended: "Verlängert",
    applied: "Vorschlag übernommen",
    dismissed: "Vorschlag verworfen",
    read: "Gelesen",
    experimentOpened: "Experiment geöffnet",
    experimentDone: "Erledigt",
    reopened: "Idee wieder geöffnet",
    keptParked: "Weiter geparkt",
    ideaApproved: "Idee übernommen (Funke)",
    ideaRejected: "Ideen-Vorschlag verworfen",
    ideaSuggestionApplied: "Ideen-Vorschlag übernommen",
    ideaSuggestionDismissed: "Ideen-Vorschlag verworfen",
  },
};

const TASK_KINDS: InboxKind[] = [
  "assigned",
  "answer",
  "draft",
  "approval",
  "expiry",
  "suggestion",
  "mention",
  "experiment_due",
  "idea_revisit",
  "idea_draft",
  "idea_suggestion",
];

/** The kinds that come first when several rows are about one task. */
const rank: Partial<Record<InboxKind, number>> = {
  draft: 0,
  idea_draft: 0,
  approval: 1,
  experiment_due: 1,
  expiry: 2,
  idea_revisit: 2,
  suggestion: 3,
  idea_suggestion: 3,
  answer: 4,
  assigned: 5,
  mention: 6,
};

/** The rows this card draws; which rows are one card is the server's `card`. */
function groupKey(item: InboxItem) {
  // A batch of drafts is the burst card's (burst.card.tsx).
  if (isBurstCard(item.card)) return null;
  if (item.portfolioSuggestionId) return item.card;
  if (!TASK_KINDS.includes(item.kind)) return null;
  if (item.task == null && item.idea == null) return null;
  return item.card;
}

type ClearStep = { name: "inbox.clear"; input: OpInput<"inbox.clear"> };

function bodyOf(
  item: InboxItem,
  kind: InboxKind,
  title: string,
  t: ReturnType<typeof useT>,
) {
  const patch = item.patch;
  const ideaPatch = item.ideaPatch as {
    title?: string;
    summary?: string | null;
  } | null;
  const proof = item.portfolioOp === "win.add";
  if (item.portfolioSuggestionId) {
    const same = proof && item.portfolioEvidence?.trim() === title.trim();
    return [same ? null : item.portfolioEvidence, item.portfolioPreview]
      .filter(Boolean)
      .join("\n\n");
  }
  switch (kind) {
    case "mention":
      return item.comment ?? undefined;
    case "suggestion":
      return (
        [
          patch?.title ? `Vorher: ${title}` : null,
          patch?.body,
          patch?.side &&
            t(
              patch.side === "sales"
                ? "projectTaskSide.moveSales"
                : "projectTaskSide.moveProduct",
            ),
        ]
          .filter(Boolean)
          .join("\n\n") || undefined
      );
    case "idea_suggestion":
      return ideaPatch?.summary ?? item.ideaComment ?? undefined;
    case "experiment_due":
      return [
        item.experimentTitle,
        item.experimentHypothesis,
        item.experimentThreshold
          ? `Schwelle: ${item.experimentThreshold}`
          : null,
      ]
        .filter(Boolean)
        .join("\n");
    case "idea_revisit":
      return [
        item.revisitTrigger ? `Auslöser: ${item.revisitTrigger}` : null,
        item.body,
      ]
        .filter(Boolean)
        .join("\n");
    case "idea_draft":
      return [item.body, item.ideaQuote ? `„${item.ideaQuote}“` : null]
        .filter(Boolean)
        .join("\n\n");
    default:
      return item.body ?? undefined;
  }
}

function useCards(items: InboxItem[], env: CardEnv): Card[] {
  const t = useT();
  const actions = useTaskActions();
  const openTask = useOpenTask();
  const navigate = useNavigate();
  const actors = useActors();
  const me = useMe();

  const selection = useSelection();
  const [returning, setReturning] = useState<string | null>(null);
  const groups = new Map<string, InboxItem[]>();
  for (const item of items) {
    const key = groupKey(item);
    if (key) groups.set(key, [...(groups.get(key) ?? []), item]);
  }

  return [...groups].map(([key, group]) => {
    const lead = [...group].sort(
      (a, b) => (rank[a.kind] ?? 9) - (rank[b.kind] ?? 9),
    )[0];
    const oldest = group.reduce((a, b) => (a.createdAt < b.createdAt ? a : b));
    const proposal = lead.portfolioSuggestionId;
    const isIdea = lead.task == null && lead.idea != null;
    const num = isIdea ? lead.idea : lead.task;
    const kind = lead.kind;
    const title = lead.portfolioTitle ?? lead.title ?? "";
    const proof = lead.portfolioOp === "win.add";
    const question =
      (kind === "answer" || kind === "assigned") && !lead.answer
        ? lead.options
        : null;
    const patch = lead.patch as { title?: string } | null;
    const task = num == null ? undefined : { num, title };

    const clears = (kinds: InboxKind[], action: string): ClearStep[] =>
      group
        .filter((item) => kinds.includes(item.kind))
        .map((item) => ({
          name: "inbox.clear",
          input: { id: item.id, action },
        }));
    /** Only inbox rows change: the first clear leads, the rest follow. */
    const clearOnly = (steps: ClearStep[], undoLabel: string) => {
      const [first, ...chain] = steps;
      return actions.run({
        task,
        name: "inbox.clear",
        input: first.input,
        chain,
        undoLabel,
      });
    };
    const own = kind === "assigned" || kind === "answer";
    const noted = isRecord(lead);

    const option = (
      [label, hint]: readonly (string | undefined)[],
      extra: Pick<CardOption, "tone" | "swipe" | "ask" | "run">,
    ): CardOption => ({ label: label as string, hint, ...extra });

    let options: CardOption[] = [];
    let choices: Card["selection"];
    let replies: Card["replies"];
    const id = num as number;
    if (proposal) {
      options = [
        option(text.option.apply, {
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              task,
              name: "suggestion.apply",
              input: { id: proposal },
              undoLabel: text.undo.applied,
            }),
        }),
        option(text.option.reject, {
          tone: "danger",
          swipe: "left",
          run: () =>
            actions.run({
              task,
              name: "suggestion.dismiss",
              input: { id: proposal },
              undoLabel: text.undo.dismissed,
            }),
        }),
      ];
    } else if (question?.length && lead.multiple) {
      const multi = selection(key, question, null, (values) =>
        actions.run({
          task,
          name: "task.answer",
          input: { id, selections: values },
          patch: { answer: values.join(" · "), selections: values },
          chain: clears(["assigned"], "answered"),
          undoLabel: text.undo.answered,
        }),
      );
      options = multi.options;
      choices = multi.selection;
    } else if (question?.length) {
      // A task's answers carry no recommendation (the API takes two or more
      // plain options), so there is no answer to designate: Enter opens the
      // details and the person picks with 1 to 4, as the keys document says.
      options = question.map((answer) => ({
        label: answer,
        run: () =>
          actions.run({
            task,
            name: "task.answer",
            input: { id, answer },
            patch: { answer },
            chain: clears(["assigned"], "answered"),
            undoLabel: text.undo.answered,
          }),
      }));
    } else if (own) {
      const steps = clears(["assigned", "answer"], "accepted");

      options = [
        option(noted ? text.option.seen : text.option.accept, {
          tone: "primary",
          swipe: "right",
          run: () =>
            // A note only needs seeing; the task stays as the agent made it.
            lead.status === "backlog" && !noted
              ? actions.run({
                  task,
                  name: "task.status",
                  input: { id, status: "todo" },
                  patch: { status: "todo" },
                  chain: steps,
                  undoLabel: text.undo.today,
                })
              : clearOnly(steps, noted ? text.undo.seen : text.undo.accepted),
        }),
        option(text.option.backlog, {
          run: () =>
            lead.status !== "backlog"
              ? actions.run({
                  task,
                  name: "task.status",
                  input: { id, status: "backlog" },
                  patch: { status: "backlog" },
                  chain: clears(["assigned", "answer"], "later"),
                  undoLabel: text.undo.backlog,
                })
              : clearOnly(
                  clears(["assigned", "answer"], "later"),
                  text.undo.later,
                ),
        }),
        option(text.option.pass, {
          ask: () => env.pickAssignee(lead.assignee),
          run: (value) => {
            const assignee = (value as string | null) ?? null;
            return actions.run({
              task,
              name: "task.assign",
              input: { id, assignee },
              patch: { assignee },
              undoLabel: text.undo.passed(assignee),
            });
          },
        }),
        {
          label: text.option.decline[0],
          hint: text.option.decline[1],
          swipe: "left",
          step: true,
          run: async () => setReturning(key),
        },
      ];
      if (returning === key) {
        options = [
          {
            label: "Abbrechen",
            step: true,
            run: async () => setReturning(null),
          },
        ];
        replies = [
          {
            label: "Zurückgeben",
            placeholder: "Grund (freiwillig)",
            maxLength: inputLimit("declineReason", me.kind),
            optional: true,
            run: async (reason) => {
              await actions.run({
                task,
                name: "task.decline",
                input: { id, ...(reason ? { reason } : {}) },
                undoLabel: text.undo.declined,
              });
              setReturning(null);
            },
          },
        ];
      }
    } else if (kind === "draft") {
      options = [
        option(noted ? text.option.keep : text.option.approve, {
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              task,
              name: "task.approve",
              input: { id },
              patch: { status: "todo" },
              undoLabel: text.undo.approved,
            }),
        }),
        option(text.option.reject, {
          tone: "danger",
          swipe: "left",
          run: () =>
            actions.run({
              task,
              name: "task.reject",
              input: { id },
              patch: { status: "trash" },
              undoLabel: text.undo.rejected,
            }),
        }),
        ...(noted
          ? []
          : [
              option(text.option.pass, {
                ask: () => env.pickAssignee(lead.assignee),
                run: (value) => {
                  const assignee = (value as string | null) ?? null;
                  return actions.run({
                    task,
                    name: "task.assign",
                    input: { id, assignee },
                    patch: { assignee },
                    undoLabel: text.undo.passed(assignee),
                  });
                },
              }),
            ]),
      ];
    } else if (kind === "approval") {
      options = [
        option(text.option.approveDone, {
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              task,
              name: "task.approve",
              input: { id },
              patch: { status: "done" },
              undoLabel: text.undo.approved,
            }),
        }),
        option(text.option.giveBack, {
          swipe: "left",
          run: () =>
            actions.run({
              task,
              name: "task.reject",
              input: { id },
              patch: { status: "todo" },
              undoLabel: text.undo.declined,
            }),
        }),
      ];
    } else if (kind === "expiry") {
      options = [
        option(text.option.extend, {
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              task,
              name: "task.extend",
              input: { id },
              undoLabel: text.undo.extended,
            }),
        }),
        option(text.option.trash, {
          tone: "danger",
          swipe: "left",
          run: () =>
            actions.run({
              task,
              name: "task.status",
              input: { id, status: "trash" },
              patch: { status: "trash" },
              undoLabel: text.undo.trashed,
            }),
        }),
      ];
    } else if (kind === "suggestion" && lead.commentId) {
      const commentId = lead.commentId;
      options = [
        option(text.option.apply, {
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              task,
              name: "suggestion.apply",
              input: { id: commentId },
              undoLabel: text.undo.applied,
            }),
        }),
        option(text.option.reject, {
          tone: "danger",
          swipe: "left",
          run: () =>
            actions.run({
              task,
              name: "suggestion.dismiss",
              input: { id: commentId },
              undoLabel: text.undo.dismissed,
            }),
        }),
      ];
    } else if (kind === "mention") {
      options = [
        option(text.option.open, {
          tone: "primary",
          run: async () => {
            openTask(id);
            await clearOnly(clears(["mention"], "opened"), text.undo.read);
          },
        }),
        option(text.option.read, {
          swipe: "right",
          run: () => clearOnly(clears(["mention"], "read"), text.undo.read),
        }),
      ];
    } else if (kind === "experiment_due") {
      options = [
        option(text.option.evaluate, {
          tone: "primary",
          run: async () => {
            void navigate({ to: "/ideen/$ref", params: { ref: ideaId(id) } });
            await clearOnly(
              clears(["experiment_due"], "opened"),
              text.undo.experimentOpened,
            );
          },
        }),
        option(text.option.done, {
          swipe: "right",
          run: () =>
            clearOnly(
              clears(["experiment_due"], "cleared"),
              text.undo.experimentDone,
            ),
        }),
      ];
    } else if (kind === "idea_revisit") {
      options = [
        option(text.option.reopen, {
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              task,
              name: "idea.reopen",
              input: { id },
              undoLabel: text.undo.reopened,
            }),
        }),
        option(text.option.keepParked, {
          swipe: "left",
          run: () =>
            clearOnly(
              clears(["idea_revisit"], "kept_parked"),
              text.undo.keptParked,
            ),
        }),
      ];
    } else if (kind === "idea_draft") {
      options = [
        option(text.option.adopt, {
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              task,
              name: "idea.approve",
              input: { id },
              undoLabel: text.undo.ideaApproved,
            }),
        }),
        option(text.option.reject, {
          tone: "danger",
          swipe: "left",
          run: () =>
            actions.run({
              task,
              name: "idea.reject",
              input: { id },
              undoLabel: text.undo.ideaRejected,
            }),
        }),
      ];
    } else if (kind === "idea_suggestion" && lead.ideaCommentId) {
      const commentId = lead.ideaCommentId;
      options = [
        option(text.option.apply, {
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              task,
              name: "idea.suggestion.apply",
              input: { id: commentId },
              undoLabel: text.undo.ideaSuggestionApplied,
            }),
        }),
        option(text.option.reject, {
          tone: "danger",
          swipe: "left",
          run: () =>
            actions.run({
              task,
              name: "idea.suggestion.dismiss",
              input: { id: commentId },
              undoLabel: text.undo.ideaSuggestionDismissed,
            }),
        }),
      ];
    }

    const left =
      kind === "expiry" && lead.expiresAt ? daysLeft(lead.expiresAt) : null;
    const ask = question?.length
      ? text.ask.question
      : noted && kind === "draft"
        ? text.ask.note
        : kind === "expiry"
          ? text.expiry(left)
          : kind === "assigned" && noted
            ? text.ask.placed
            : kind === "assigned" || kind === "answer"
              ? text.ask.assigned
              : proposal && proof
                ? text.ask.proof
                : proposal
                  ? text.ask.suggestion
                  : kind === "idea_draft" && lead.sourceId
                    ? text.ask.idea_draft_source
                    : text.ask[kind as keyof typeof text.ask];
    const dueOn = lead.dueOn ?? lead.experimentDueOn ?? lead.revisitOn;
    const due = kind === "expiry" ? lead.expiresAt?.slice(0, 10) : dueOn;
    const handle =
      kind === "approval" ? (lead.assignee ?? lead.from) : lead.from;
    const sender = handle ? actors.byHandle.get(handle) : undefined;
    const body = [
      kind === "assigned" && lead.comment,
      own &&
        lead.stand &&
        `Weiter · ${lead.stand.next}\nOffen · ${lead.stand.open}`,
      bodyOf(lead, kind, title, t),
    ]
      .filter(Boolean)
      .join("\n");
    const ref = proposal
      ? "Asse"
      : num == null
        ? undefined
        : isIdea
          ? ideaId(num)
          : taskId(num);
    const who = sender?.kind === "human" ? sender.name : (handle ?? "");
    const whyOf = text.why[proof ? "proof" : (kind as keyof typeof text.why)];
    const returned = kind === "assigned" && !!lead.commentId;
    const why = returned
      ? `${who} hat dir die Aufgabe zurückgegeben.`
      : kind === "draft" && noted
        ? text.why.note(who)
        : kind === "assigned" && noted
          ? text.why.placed(who)
          : typeof whyOf === "function"
            ? whyOf(who)
            : whyOf;
    const draft = kind === "draft" || kind === "idea_draft" || proof;

    return {
      key,
      type: "task",
      due: due ?? undefined,
      at: oldest.createdAt,
      eyebrow: returned
        ? "Zurückgegeben"
        : proof
          ? text.eyebrow.proof
          : text.eyebrow[kind as keyof typeof text.eyebrow],
      chip:
        kind === "approval" || kind === "experiment_due"
          ? "gold"
          : draft
            ? "draft"
            : undefined,
      draft,
      from: handle
        ? {
            handle,
            kind: sender?.kind ?? lead.fromKind ?? null,
            viaAgent: lead.assignmentAgent,
          }
        : null,
      title: kind === "suggestion" && patch?.title ? patch.title : title,
      body: body || undefined,
      ask,
      why,
      question: !!question?.length,
      // Under Notiert, many drafts are one line: a harvest by its source,
      // an agent's own drafts (inbox-cards.ts ownAgentDraft) by the agent.
      batch:
        kind === "draft" && lead.sourceId
          ? {
              key: `harvest:${lead.sourceId}`,
              label: text.harvest,
            }
          : kind === "draft" &&
              lead.from &&
              (!lead.assignee || lead.assignee === me.handle)
            ? {
                key: `drafts:${lead.from}`,
                label: (count: number) =>
                  t("inbox.draftBundle", {
                    count,
                    agent: lead.from as string,
                  }),
              }
            : undefined,
      askTone: left !== null && left <= 1 ? "danger" : undefined,
      meta: [
        kind === "expiry" ? `Im Backlog seit ${timeAgo(oldest.createdAt)}` : "",
        dueOn && kind !== "expiry" ? `Fällig ${dueLabel(dueOn)}` : "",
        ref ?? "",
      ].filter(Boolean),
      project: lead.project ?? undefined,
      options,
      selection: choices,
      replies,
      detail:
        num == null || isIdea || proposal ? undefined : (
          <TaskDetail num={num} why={why} body={body || undefined} />
        ),
      open:
        num == null
          ? undefined
          : isIdea
            ? () =>
                void navigate({
                  to: "/ideen/$ref",
                  params: { ref: ideaId(num) },
                })
            : () => openTask(num),
      items: group,
    } satisfies Card;
  });
}

export const cardType: CardType = { id: "task", groupKey, useCards };
