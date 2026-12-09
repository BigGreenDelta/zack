import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { useState } from "react";
import { ChangeDetail } from "../../history/ChangeDetail";
import { excerpt, fieldChange } from "../../history/describe";
import { useT } from "../../i18n";
import { errorText, op, opQuery } from "../../lib/api";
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

const dateFormat = new Intl.DateTimeFormat("de-DE", {
  day: "numeric",
  month: "long",
  year: "numeric",
});

type TaskHistoryLine = {
  text: string;
  detail?: string;
};

/** One German summary + optional quoted first line per audited change. */
export function describeTaskEvent(
  event: Event,
  byId: Map<string, Actor>,
): TaskHistoryLine {
  const after = (event.after ?? {}) as Record<string, unknown>;
  const before = (event.before ?? {}) as Record<string, unknown>;
  const str = (value: unknown) => (typeof value === "string" ? value : "");
  switch (event.op) {
    case "task.create":
      return { text: "hat die Aufgabe angelegt" };
    case "task.status":
    case "task.claim":
      return {
        text: `Status: ${statusLabel[after.status as keyof typeof statusLabel] ?? after.status}`,
      };
    case "task.approve":
      return { text: "hat freigegeben" };
    case "task.reject":
      return { text: "hat abgelehnt" };
    case "task.decline":
      return { text: "hat zurückgegeben" };
    case "task.assign": {
      const who = byId.get(String(after.assigneeId));
      return {
        text: who
          ? `hat zugewiesen an ${who.kind === "agent" ? who.handle : who.name}`
          : "hat die Zuweisung entfernt",
      };
    }
    case "todo.plan": {
      const on = str(after.plannedOn);
      return {
        text: on
          ? `hat für den ${dateFormat.format(new Date(`${on}T12:00:00`))} eingeplant`
          : "hat die Tagesplanung entfernt",
      };
    }
    case "task.update": {
      if (event.entity === "comment") {
        return {
          text: "hat eine Änderung vorgeschlagen",
          detail: excerpt(after.body),
        };
      }
      const changed = Object.keys(after).filter(
        (key) =>
          key !== "updatedAt" &&
          JSON.stringify(after[key]) !== JSON.stringify(before[key]),
      );
      if (changed.includes("priority"))
        return {
          text: `Priorität: ${priorityLabel[after.priority as keyof typeof priorityLabel]}`,
        };
      if (changed.includes("weight"))
        return {
          text: `Gewicht: ${weightLabel[after.weight as keyof typeof weightLabel]}`,
        };
      if (changed.includes("title"))
        return { text: "hat den Titel geändert", detail: excerpt(after.title) };
      if (changed.includes("body"))
        return { text: "hat die Beschreibung geändert" };
      if (changed.includes("projectId"))
        return { text: "hat das Projekt geändert" };
      if (changed.includes("dueOn"))
        return {
          text: str(after.dueOn)
            ? `Fällig: ${dateFormat.format(new Date(`${str(after.dueOn)}T12:00:00`))}`
            : "hat die Fälligkeit entfernt",
        };
      if (changed.includes("options"))
        return { text: "hat die Antwortoptionen geändert" };
      return { text: "hat Details geändert" };
    }
    case "task.block":
      return {
        text: "hat blockiert",
        detail: excerpt(after.blocker),
      };
    case "task.unblock":
      return { text: "hat den Blocker aufgehoben" };
    case "task.answer":
      return {
        text: "hat geantwortet",
        detail: excerpt(after.answer),
      };
    case "task.link":
      return { text: "hat eine Verknüpfung hinzugefügt" };
    case "task.unlink":
      return { text: "hat eine Verknüpfung entfernt" };
    case "task.extend":
      return { text: "hat 7 Tage verlängert" };
    case "task.restore":
      return { text: "hat aus dem Papierkorb geholt" };
    case "comment.add":
      return {
        text: "hat kommentiert",
        detail: excerpt(after.body),
      };
    case "suggestion.apply":
      return { text: "hat einen Vorschlag übernommen" };
    case "suggestion.dismiss":
      return { text: "hat einen Vorschlag verworfen" };
    case "run.start":
      return { text: "hat die Arbeit begonnen" };
    case "run.heartbeat":
      return { text: "arbeitet weiter" };
    case "run.finish":
      return {
        text: "hat die Arbeit beendet",
        detail:
          excerpt(after.evidence) ??
          (Array.isArray(after.bullets)
            ? excerpt(after.bullets[0])
            : undefined),
      };
    case "run.cancel":
      return { text: "hat den Abbruch angefordert" };
    case "history.revert":
      return { text: "hat eine Änderung rückgängig gemacht" };
    case "sweep":
      return { text: "Automatisch aufgeräumt" };
    default:
      return { text: event.op };
  }
}

/** The audit trail of a task, collapsed by default, with revert per entry. */
export function History({ num }: { num: number }) {
  const [open, setOpen] = useState(false);
  const { data } = useQuery({
    ...opQuery("history.list", { task: num, limit: 50 }),
    enabled: open,
  });
  const t = useT();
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
    onError: (error) => toast.error(errorText(error)),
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
        className="press -mx-2 flex items-center gap-1.5 rounded-control px-2 py-1 text-meta font-semibold text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid max-sm:min-h-11 pointer-coarse:min-h-11"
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
            const summary = describeTaskEvent(event, actors.byId);
            const owner =
              event.forOwnerId && actors.byId.get(event.forOwnerId)?.name;
            const delegation =
              event.forOwnerId &&
              (owner
                ? t("taskHandover.forOwner", { owner })
                : t("taskHandover.forOwnPerson"));
            const line = (
              <>
                <span className="block">
                  {actor ? (
                    <ActorName actor={actor} className="mr-1 text-text" />
                  ) : (
                    <span className="mr-1 text-text">System</span>
                  )}
                  {event.forOwnerId && event.op === "task.stand"
                    ? t("taskHandover.updatedStand")
                    : summary.text}
                  {delegation && ` · ${delegation}`}
                  {viaLabel[event.via] && (
                    <span className="ml-1.5 rounded-[4px] border border-line px-1 font-mono text-[10px] text-text-3">
                      {viaLabel[event.via]}
                    </span>
                  )}
                </span>
                {summary.detail && (
                  <span className="mt-0.5 block line-clamp-2 text-[12px] text-text-3">
                    {summary.detail}
                  </span>
                )}
              </>
            );
            return (
              <li key={event.id} className="group rounded-control text-meta">
                <div className="flex min-h-8 items-start gap-2 py-1">
                  {change ? (
                    <button
                      type="button"
                      aria-expanded={isOpen}
                      onClick={() => toggle(event.id)}
                      className="min-w-0 flex-1 rounded-[4px] text-left text-text-2 outline-none transition-colors duration-150 hover-fine:text-text focus-visible:outline-solid max-sm:py-1 pointer-coarse:py-1"
                    >
                      {line}
                    </button>
                  ) : (
                    <span className="min-w-0 flex-1 text-text-2">{line}</span>
                  )}
                  <time
                    dateTime={event.at}
                    className="mt-0.5 shrink-0 text-[12px] text-text-3"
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
                      className="-my-1 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 max-sm:size-11 max-sm:opacity-100 pointer-coarse:size-11 pointer-coarse:opacity-100"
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
