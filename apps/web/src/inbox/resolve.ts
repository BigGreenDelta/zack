import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import type { OpInput } from "@zack/core";
import { useCallback } from "react";
import { ideaId } from "../ideas/model";
import { op } from "../lib/api";
import { openSettings } from "../settings/Settings";
import { shellQueries } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { useTaskActions } from "../tasks/actions";
import type { Direction, InboxCard, InboxItem, InboxKind } from "./model";

type ClearStep = { name: "inbox.clear"; input: OpInput<"inbox.clear"> };
export type ResolveExtra = { assignee?: string | null; answer?: string };

const inboxKey = shellQueries.inbox.queryKey;

/** Hides a card's items in the inbox cache (and the rail count), or shows them again. */
export function useInboxCache() {
  const client = useQueryClient();
  return useCallback(
    (items: InboxItem[], mode: "hide" | "show") => {
      const ids = new Set(items.map((item) => item.id));
      void client.cancelQueries({ queryKey: inboxKey });
      client.setQueryData<InboxItem[]>(inboxKey, (rows = []) => {
        const rest = rows.filter((row) => !ids.has(row.id));
        return mode === "hide" ? rest : [...rest, ...items];
      });
    },
    [client],
  );
}

/**
 * Carries out what a direction means for a card, through the shared task
 * actions: optimistic, with an undo toast, and undoable with Z as one step
 * even when it takes several ops. Resolves to false when the server refused.
 */
export function useResolveCard() {
  const actions = useTaskActions();
  const openTask = useOpenTask();
  const navigate = useNavigate();
  const cache = useInboxCache();

  return useCallback(
    async (card: InboxCard, dir: Direction | "answer", extra: ResolveExtra) => {
      const id = card.num;
      if (id === null && card.kind === "agent_connected") {
        // A new or cut connection: reading it is all; /agents has the rest.
        if (dir !== "accept") return false;
        cache(card.items, "hide");
        try {
          await actions.run({
            name: "inbox.clear",
            input: { id: card.row.id, action: "read" },
            undoLabel: "Gelesen",
          });
          return true;
        } catch {
          cache(card.items, "show");
          return false;
        }
      }
      if (card.kind === "notice") {
        if (dir !== "accept" && dir !== "drop") return false;
        cache(card.items, "hide");
        try {
          await op("inbox.clear", { id: card.row.id, action: "read" });
          if (dir === "accept") openSettings();
          return true;
        } catch {
          cache(card.items, "show");
          return false;
        }
      }
      if (id === null) {
        const proposal = card.row.portfolioSuggestionId;
        if (!proposal || (dir !== "accept" && dir !== "drop")) return false;
        cache(card.items, "hide");
        try {
          await actions.run({
            name: dir === "accept" ? "suggestion.apply" : "suggestion.dismiss",
            input: { id: proposal },
            undoLabel:
              dir === "accept" ? "Vorschlag übernommen" : "Vorschlag verworfen",
          });
          return true;
        } catch {
          cache(card.items, "show");
          return false;
        }
      }
      const task = { num: id, title: card.title };
      const clears = (kinds: InboxKind[], action: string): ClearStep[] =>
        card.items
          .filter((item) => kinds.includes(item.kind))
          .map((item) => ({
            name: "inbox.clear",
            input: { id: item.id, action },
          }));
      /** Only inbox items change: the first clear leads, the rest follow. */
      const clearOnly = (steps: ClearStep[], undoLabel: string) => {
        const [first, ...chain] = steps;
        return actions.run({ task, ...first, chain, undoLabel });
      };

      cache(card.items, "hide");
      try {
        const own = card.kind === "assigned" || card.kind === "answer";
        if (dir === "answer" && extra.answer) {
          await actions.run({
            task,
            name: "task.answer",
            input: { id, answer: extra.answer },
            patch: { answer: extra.answer },
            chain: clears(["assigned"], "answered"),
            undoLabel: "Beantwortet",
          });
        } else if (dir === "pass") {
          const assignee = extra.assignee ?? null;
          await actions.run({
            task,
            name: "task.assign",
            input: { id, assignee },
            patch: { assignee },
            undoLabel: assignee
              ? `Weitergegeben an @${assignee}`
              : "Zuweisung entfernt",
          });
        } else if (own && dir === "accept") {
          const steps = clears(["assigned", "answer"], "accepted");
          if (card.row.status === "backlog")
            await actions.run({
              task,
              name: "task.status",
              input: { id, status: "todo" },
              patch: { status: "todo" },
              chain: steps,
              undoLabel: "In Heute",
            });
          else await clearOnly(steps, "Angenommen");
        } else if (own && dir === "later") {
          const steps = clears(["assigned", "answer"], "later");
          if (card.row.status !== "backlog")
            await actions.run({
              task,
              name: "task.status",
              input: { id, status: "backlog" },
              patch: { status: "backlog" },
              chain: steps,
              undoLabel: "In den Backlog",
            });
          else await clearOnly(steps, "Später");
        } else if (own && dir === "drop") {
          // Not mine to throw away: it goes back to whoever created it.
          const creator =
            card.row.fromKind === "human" ? card.row.from : undefined;
          await actions.run({
            task,
            name: "task.decline",
            input: { id },
            patch: creator ? { assignee: creator } : undefined,
            undoLabel: "Zurückgegeben",
          });
        } else if (card.kind === "expiry" && dir === "drop") {
          await actions.run({
            task,
            name: "task.status",
            input: { id, status: "trash" },
            patch: { status: "trash" },
            undoLabel: "Weg damit",
          });
        } else if (card.kind === "draft" || card.kind === "approval") {
          const draft = card.kind === "draft";
          if (dir === "accept")
            await actions.run({
              task,
              name: "task.approve",
              input: { id },
              patch: { status: draft ? "todo" : "done" },
              undoLabel: "Freigegeben",
            });
          else
            await actions.run({
              task,
              name: "task.reject",
              input: { id },
              patch: { status: draft ? "trash" : "todo" },
              undoLabel: draft ? "Verworfen" : "Zurückgegeben",
            });
        } else if (card.kind === "expiry") {
          await actions.run({
            task,
            name: "task.extend",
            input: { id },
            undoLabel: "Verlängert",
          });
        } else if (card.kind === "suggestion" && card.row.commentId) {
          await actions.run({
            task,
            name: dir === "accept" ? "suggestion.apply" : "suggestion.dismiss",
            input: { id: card.row.commentId },
            undoLabel:
              dir === "accept" ? "Vorschlag übernommen" : "Vorschlag verworfen",
          });
        } else if (card.kind === "mention") {
          if (dir === "accept") openTask(id);
          await clearOnly(
            clears(["mention"], dir === "accept" ? "opened" : "read"),
            "Gelesen",
          );
        } else if (card.kind === "experiment_due") {
          if (dir === "accept") {
            void navigate({
              to: "/ideen/$ref",
              params: { ref: ideaId(id) },
            });
          }
          await clearOnly(
            clears(["experiment_due"], dir === "accept" ? "opened" : "cleared"),
            dir === "accept" ? "Experiment geöffnet" : "Erledigt",
          );
        } else if (card.kind === "idea_revisit") {
          if (dir === "accept") {
            await actions.run({
              task,
              name: "idea.reopen",
              input: { id },
              undoLabel: "Idee wieder geöffnet",
            });
          } else {
            await clearOnly(
              clears(["idea_revisit"], "kept_parked"),
              "Weiter geparkt",
            );
          }
        } else if (card.kind === "idea_draft") {
          await actions.run({
            task,
            name: dir === "accept" ? "idea.approve" : "idea.reject",
            input: { id },
            undoLabel:
              dir === "accept"
                ? "Idee übernommen (Funke)"
                : "Ideen-Vorschlag verworfen",
          });
        } else if (card.kind === "idea_suggestion" && card.row.ideaCommentId) {
          await actions.run({
            task,
            name:
              dir === "accept"
                ? "idea.suggestion.apply"
                : "idea.suggestion.dismiss",
            input: { id: card.row.ideaCommentId },
            undoLabel:
              dir === "accept"
                ? "Ideen-Vorschlag übernommen"
                : "Ideen-Vorschlag verworfen",
          });
        }
        return true;
      } catch {
        cache(card.items, "show");
        return false;
      }
    },
    [actions, cache, navigate, openTask],
  );
}
