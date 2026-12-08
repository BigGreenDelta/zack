import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { useState } from "react";
import { ChangeDetail } from "../../history/ChangeDetail";
import { fieldChange } from "../../history/describe";
import { revertError } from "../../history/undo";
import { op, opQuery } from "../../lib/api";
import { useActors, useProjects } from "../../shell/data";
import { ActorName } from "../../ui/Avatar";
import { Button } from "../../ui/Button";
import { cx } from "../../ui/cx";
import { IconChevron, IconUndo } from "../../ui/icons";
import { toast } from "../../ui/Toast";
import {
  type Actor,
  priorityLabel,
  statusLabel,
  timeAgo,
  weightLabel,
} from "../model";

type Event = OpOutput<"history.list">[number];

const viaLabel: Partial<Record<Event["via"], string>> = {
  cli: "CLI",
  mcp: "MCP",
  slack: "Slack",
  api: "API",
};

/** One German line per audited change. */
function describe(event: Event, byId: Map<string, Actor>) {
  const after = (event.after ?? {}) as Record<string, unknown>;
  const before = (event.before ?? {}) as Record<string, unknown>;
  switch (event.op) {
    case "task.create":
      return "hat die Aufgabe angelegt";
    case "task.status":
    case "task.claim":
      return `Status: ${statusLabel[after.status as keyof typeof statusLabel] ?? after.status}`;
    case "task.approve":
      return "hat freigegeben";
    case "task.reject":
      return "hat abgelehnt";
    case "task.decline":
      return "hat zurückgegeben";
    case "task.assign": {
      const who = byId.get(String(after.assigneeId));
      return who
        ? `hat zugewiesen an ${who.kind === "agent" ? who.handle : who.name}`
        : "hat die Zuweisung entfernt";
    }
    case "task.update": {
      const changed = Object.keys(after).filter(
        (key) =>
          key !== "updatedAt" &&
          JSON.stringify(after[key]) !== JSON.stringify(before[key]),
      );
      if (changed.includes("priority"))
        return `Priorität: ${priorityLabel[after.priority as keyof typeof priorityLabel]}`;
      if (changed.includes("weight"))
        return `Gewicht: ${weightLabel[after.weight as keyof typeof weightLabel]}`;
      if (changed.includes("title")) return "hat den Titel geändert";
      if (changed.includes("body")) return "hat die Beschreibung geändert";
      if (changed.includes("projectId")) return "hat das Projekt geändert";
      if (changed.includes("dueOn")) return "hat die Fälligkeit geändert";
      if (changed.includes("options"))
        return "hat die Antwortoptionen geändert";
      return event.entity === "comment"
        ? "hat eine Änderung vorgeschlagen"
        : "hat Details geändert";
    }
    case "task.block":
      return "hat einen Blocker gesetzt";
    case "task.unblock":
      return "hat den Blocker aufgehoben";
    case "task.answer":
      return `hat geantwortet: ${after.answer ?? ""}`;
    case "task.link":
      return "hat eine Verknüpfung hinzugefügt";
    case "task.unlink":
      return "hat eine Verknüpfung entfernt";
    case "task.extend":
      return "hat die Frist verlängert";
    case "task.restore":
      return "hat aus dem Papierkorb geholt";
    case "comment.add":
      return "hat kommentiert";
    case "suggestion.apply":
      return "hat einen Vorschlag übernommen";
    case "suggestion.dismiss":
      return "hat einen Vorschlag verworfen";
    case "run.start":
      return "hat die Arbeit begonnen";
    case "run.heartbeat":
      return "arbeitet weiter";
    case "run.finish":
      return "hat die Arbeit beendet";
    case "run.cancel":
      return "hat den Abbruch angefordert";
    case "history.revert":
      return "hat eine Änderung rückgängig gemacht";
    case "sweep":
      return "Automatisch aufgeräumt";
    default:
      return event.op;
  }
}

/** The audit trail of a task, collapsed by default, with revert per entry. */
export function History({ num }: { num: number }) {
  const [open, setOpen] = useState(false);
  const { data } = useQuery({
    ...opQuery("history.list", { task: num, limit: 50 }),
    enabled: open,
  });
  const actors = useActors();
  const projects = useProjects();
  const lookup = {
    actor: (id: unknown) =>
      typeof id === "string" ? actors.byId.get(id) : undefined,
    project: (id: unknown) =>
      typeof id === "string" ? projects.byId.get(id) : undefined,
  };
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const toggle = (id: string) =>
    setExpanded((current) => {
      const next = new Set(current);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const client = useQueryClient();
  const revert = useMutation({
    mutationFn: (id: string) => op("history.revert", { id }),
    onSuccess: () => toast("Rückgängig gemacht."),
    onError: (error) => toast.error(revertError(error)),
    onSettled: () => client.invalidateQueries({ queryKey: ["op"] }),
  });
  const events = data ?? [];
  const reverted = new Set(events.map((e) => e.revertsId).filter(Boolean));
  return (
    <section aria-label="Verlauf">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="press -mx-2 flex items-center gap-1.5 rounded-control px-2 py-1 text-meta font-semibold text-text-2 outline-none hover-fine:text-text-2 focus-visible:outline-solid"
      >
        <IconChevron
          size={12}
          className={cx(
            "transition-transform duration-150",
            open && "rotate-90",
          )}
        />
        Verlauf
      </button>
      {open && (
        <ol className="mt-2 flex flex-col">
          {events.length === 0 && data && (
            <li className="py-1 text-meta text-text-3">
              Noch nichts passiert.
            </li>
          )}
          {events.map((event) => {
            const actor = event.actorId
              ? actors.byId.get(event.actorId)
              : undefined;
            const canRevert =
              event.op !== "history.revert" && !reverted.has(event.id);
            const change = fieldChange(event, lookup);
            const isOpen = expanded.has(event.id);
            const line = (
              <>
                {actor ? (
                  <ActorName actor={actor} className="mr-1 text-text" />
                ) : (
                  <span className="mr-1 text-text">System</span>
                )}
                {describe(event, actors.byId)}
                {viaLabel[event.via] && (
                  <span className="ml-1.5 rounded-[4px] border border-line px-1 font-mono text-[10px] text-text-3">
                    {viaLabel[event.via]}
                  </span>
                )}
              </>
            );
            return (
              <li key={event.id} className="group rounded-control text-meta">
                <div className="flex min-h-8 items-center gap-2">
                  {change ? (
                    <button
                      type="button"
                      aria-expanded={isOpen}
                      onClick={() => toggle(event.id)}
                      className="min-w-0 flex-1 truncate rounded-[4px] text-left text-text-2 outline-none transition-colors duration-150 hover-fine:text-text focus-visible:outline-solid"
                    >
                      {line}
                    </button>
                  ) : (
                    <span className="min-w-0 flex-1 truncate text-text-2">
                      {line}
                    </span>
                  )}
                  <time
                    dateTime={event.at}
                    className="shrink-0 text-[12px] text-text-3"
                  >
                    {timeAgo(event.at)}
                  </time>
                  {canRevert && (
                    <Button
                      variant="ghost"
                      size="sm"
                      square
                      aria-label="Rückgängig machen"
                      title="Rückgängig machen"
                      disabled={revert.isPending}
                      onClick={() => revert.mutate(event.id)}
                      className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100 max-sm:opacity-100"
                      icon={<IconUndo size={14} />}
                    />
                  )}
                </div>
                {change && isOpen && (
                  <ChangeDetail change={change} className="pb-2" />
                )}
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}
