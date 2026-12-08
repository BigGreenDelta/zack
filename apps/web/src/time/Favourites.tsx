import { useQuery } from "@tanstack/react-query";
import { useEffect } from "react";
import { errorText, opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import type { TaskDetail } from "../tasks/model";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { IconPlay } from "../ui/icons";
import { toast } from "../ui/Toast";
import { useTimeWrite } from "./actions";

type Capsule =
  | {
      kind: "favourite";
      key: string;
      id: string;
      label: string;
      projectSlug?: string;
      taskNum?: number;
      description: string;
    }
  | {
      kind: "recent";
      key: string;
      entryId: string;
      label: string;
      projectSlug?: string;
      taskNum?: number;
      description: string;
    };

export function FavouritesStrip({
  hotkey = false,
  onStarted,
}: {
  hotkey?: boolean;
  onStarted?: () => void;
}) {
  const projects = useProjects();
  const query = useQuery(opQuery("time.favourites", { limit: 6 }));
  const { write, busy } = useTimeWrite();
  const data = query.data;

  const capsules: Capsule[] = [];
  for (const fav of data?.favourites ?? []) {
    const label =
      fav.label ||
      fav.description ||
      fav.task?.title ||
      fav.project?.name ||
      "Ohne Projekt";
    capsules.push({
      kind: "favourite",
      key: `fav:${fav.id}`,
      id: fav.id,
      label,
      projectSlug: fav.project?.slug,
      taskNum: fav.task?.num,
      description: fav.description,
    });
  }
  for (const rec of data?.recents ?? []) {
    if (capsules.length >= 6) break;
    const label =
      rec.description || rec.task?.title || rec.project?.name || "Ohne Projekt";
    capsules.push({
      kind: "recent",
      key: `rec:${rec.entryId}`,
      entryId: rec.entryId,
      label,
      projectSlug: rec.project?.slug,
      taskNum: rec.task?.num,
      description: rec.description,
    });
  }

  async function startCapsule(item: Capsule) {
    try {
      await write(
        "time.start",
        item.kind === "favourite"
          ? { favourite: item.id }
          : { from: item.entryId },
        "Timer gestartet",
      );
      onStarted?.();
    } catch (err) {
      toast.error(errorText(err));
    }
  }

  useEffect(() => {
    if (!hotkey || !capsules.length) return;
    function onKey(event: KeyboardEvent) {
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable) &&
        (target as HTMLInputElement).value
      ) {
        return;
      }
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      const num = Number(event.key);
      if (num >= 1 && num <= Math.min(6, capsules.length)) {
        const chosen = capsules[num - 1];
        if (!chosen) return;
        event.preventDefault();
        void startCapsule(chosen);
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  if (!capsules.length) return null;

  return (
    <section className="space-y-1.5" aria-label="Favoriten und Zuletzt">
      <div className="flex items-center justify-between gap-2 text-[12px] text-text-3">
        <span>Zuletzt & Angeheftet</span>
        {hotkey && (
          <span className="font-mono">Tasten 1–{capsules.length}</span>
        )}
      </div>
      <div className="flex flex-wrap gap-1.5">
        {capsules.map((item, index) => (
          <div
            key={item.key}
            className="glass-tile inline-flex max-w-full items-center gap-1 rounded-full border border-line pl-2.5 pr-1 py-1"
          >
            <button
              type="button"
              disabled={busy}
              className="inline-flex min-h-8 min-w-0 items-center gap-1.5 text-left text-meta text-text hover-fine:text-strom"
              title={`${item.label} starten`}
              onClick={() => void startCapsule(item)}
            >
              {hotkey && (
                <span className="font-mono text-[11px] text-text-3">
                  {index + 1}
                </span>
              )}
              {item.kind === "favourite" ? (
                <span className="text-[11px] text-strom" aria-hidden="true">
                  ★
                </span>
              ) : (
                <IconPlay size={12} className="shrink-0 text-text-3" />
              )}
              {item.projectSlug && (
                <Bead hue={projects.hue(item.projectSlug)} />
              )}
              {item.taskNum && (
                <span className="font-mono text-[11px] text-text-3">
                  Z-{item.taskNum}
                </span>
              )}
              <span className="max-w-[180px] truncate">{item.label}</span>
            </button>
            <button
              type="button"
              disabled={busy}
              className="inline-flex size-7 shrink-0 items-center justify-center rounded-full text-[12px] text-text-3 hover-fine:bg-fill-2 hover-fine:text-text"
              title={item.kind === "favourite" ? "Lösen" : "Anheften"}
              aria-label={
                item.kind === "favourite"
                  ? `${item.label} lösen`
                  : `${item.label} anheften`
              }
              onClick={() => {
                if (item.kind === "favourite") {
                  void write(
                    "time.favourite_delete",
                    { id: item.id },
                    "Favorit gelöst",
                  ).catch((err) => toast.error(errorText(err)));
                } else {
                  void write(
                    "time.favourite_save",
                    { from: item.entryId },
                    "Als Favorit angeheftet",
                  ).catch((err) => toast.error(errorText(err)));
                }
              }}
            >
              {item.kind === "favourite" ? "×" : "☆"}
            </button>
          </div>
        ))}
      </div>
    </section>
  );
}

export function PinTaskButton({ task }: { task: TaskDetail }) {
  const query = useQuery(opQuery("time.favourites", { limit: 1 }));
  const { write, busy } = useTimeWrite();
  if (!task.project || task.status === "draft" || task.status === "trash")
    return null;
  const existing = query.data?.favourites.find(
    (fav) => fav.task?.num === task.num && !fav.description,
  );
  return (
    <Button
      size="sm"
      variant="ghost"
      disabled={busy}
      onClick={() => {
        if (existing) {
          void write(
            "time.favourite_delete",
            { id: existing.id },
            "Favorit gelöst",
          ).catch((err) => toast.error(errorText(err)));
        } else {
          void write(
            "time.favourite_save",
            { task: task.num, label: task.title.slice(0, 60) },
            "Aufgabe als Timer-Favorit angeheftet",
          ).catch((err) => toast.error(errorText(err)));
        }
      }}
    >
      {existing ? "Angeheftet" : "Anheften"}
    </Button>
  );
}
