import { useState } from "react";
import { type PlainKey, useLanguage, useT } from "../i18n";
import { errorText } from "../lib/api";
import { inputLimit } from "../lib/limits";
import { useMe } from "../shell/data";
import type { Project } from "../tasks/model";
import { cx } from "../ui/cx";
import { IconCheck } from "../ui/icons";
import { menuItem, Popover } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { useProjectActions } from "./data";

type Health = Project["health"];

const healths: readonly Health[] = ["on_track", "at_risk", "off_track"];

export const healthKey: Record<Health, PlainKey> = {
  on_track: "webProjects.healthOnTrack",
  at_risk: "webProjects.healthAtRisk",
  off_track: "webProjects.healthOffTrack",
};

/**
 * The light of each health. The dot carries the colour; the label stays in
 * `text-2`, so it reads at 4.5:1 in every look, also Schlicht hell.
 */
const dot: Record<Health, string> = {
  on_track: "bg-minze",
  at_risk: "bg-bernstein",
  off_track: "bg-glut",
};

export function HealthDot({
  health,
  className,
}: {
  health: Health;
  className?: string;
}) {
  return (
    <span
      aria-hidden="true"
      className={cx("size-2 shrink-0 rounded-full", dot[health], className)}
    />
  );
}

/**
 * A project's health in a list row: on track carries no light at all (only
 * the exceptions are coloured), at risk and off track say so, and what drives it (blocked, overdue) follows in `text-3`
 * when there is any. Not interactive; the row opens the project.
 */
export function ProjectHealthPill({ project }: { project: Project }) {
  const t = useT();
  const label = t(healthKey[project.health]);
  const quiet = project.health === "on_track";
  const hints = [
    project.blockedCount > 0 &&
      t("webProjects.healthBlocked", { count: project.blockedCount }),
    project.overdueCount > 0 &&
      t("webProjects.healthOverdue", { count: project.overdueCount }),
  ].filter(Boolean);
  return (
    <span
      title={[label, ...hints].join(" · ")}
      className="flex min-w-0 items-center gap-1.5 text-meta whitespace-nowrap"
    >
      {!quiet && <HealthDot health={project.health} />}
      <span className={cx("text-text-2", quiet ? "sr-only" : "max-sm:sr-only")}>
        {label}
      </span>
      {hints.length > 0 && (
        <span className="tabular text-text-3 max-md:hidden">
          {hints.join(" · ")}
        </span>
      )}
    </span>
  );
}

/**
 * The health on the project page, one click to change: pick On track, At
 * risk or Off track (or hand it back to Automatic), optionally with one line
 * of what changed, which becomes the project's Stand in the same write.
 * Picking a health saves at once; Enter in the line saves the line alone.
 */
export function ProjectHealthPicker({ project }: { project: Project }) {
  const t = useT();
  const language = useLanguage();
  const me = useMe();
  const actions = useProjectActions();
  const [open, setOpen] = useState(false);
  const [note, setNote] = useState("");
  const label = t(healthKey[project.health]);
  const manual = project.healthSource === "manual";

  /** `undefined`: the line alone, sent without a health, so a health set
   *  meanwhile (here or by someone else) is never overwritten or reset. */
  const save = (health: Health | null | undefined) => {
    const text = note.trim();
    setOpen(false);
    setNote("");
    void actions
      .setHealth(project, health, text, me.id)
      .then(() =>
        toast(
          t("webProjects.healthSaved", {
            name: project.name,
            health:
              health === null
                ? t("webProjects.healthAuto")
                : t(healthKey[health ?? project.health]),
          }),
        ),
      )
      .catch((error) => toast.error(errorText(error, language)));
  };

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) setNote("");
      }}
      align="start"
      className="w-[min(300px,calc(100vw-32px))] p-1.5"
      trigger={
        <button
          type="button"
          aria-label={t("webProjects.healthChange", {
            health: label,
            name: project.name,
          })}
          className="press -my-1 flex min-h-7 items-center gap-1.5 rounded-full px-2 text-meta font-medium text-text-2 outline-none transition-[background-color,color] duration-150 ease-[var(--ease-out)] hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-2 focus-visible:outline-strom data-[popup-open]:bg-fill-2 data-[popup-open]:text-text pointer-coarse:min-h-11"
        >
          <HealthDot health={project.health} />
          {label}
        </button>
      }
    >
      <div className="px-2.5 pt-1.5 pb-1 text-eyebrow font-semibold text-text-3">
        {t("webProjects.healthTitle")}
      </div>
      {healths.map((health) => {
        const current = manual && project.health === health;
        return (
          <button
            key={health}
            type="button"
            aria-pressed={current}
            onClick={() => save(health)}
            className={cx(
              menuItem,
              "w-full text-text hover-fine:bg-fill-2 focus-visible:bg-fill-3",
            )}
          >
            <span className="flex w-4 justify-center">
              <HealthDot health={health} />
            </span>
            <span className="flex-1 truncate text-left">
              {t(healthKey[health])}
            </span>
            {current && <IconCheck size={14} className="text-text-2" />}
          </button>
        );
      })}
      <button
        type="button"
        aria-pressed={!manual}
        onClick={() => save(null)}
        className={cx(
          menuItem,
          "h-auto min-h-9 w-full py-1.5 text-text hover-fine:bg-fill-2 focus-visible:bg-fill-3",
        )}
      >
        <span className="flex w-4 justify-center">
          <span
            aria-hidden="true"
            className="size-2 rounded-full border border-contrast/40"
          />
        </span>
        <span className="flex min-w-0 flex-1 flex-col text-left">
          <span className="truncate">{t("webProjects.healthAuto")}</span>
          <span className="truncate text-[12.5px] font-normal text-text-3">
            {t("webProjects.healthAutoHint")}
          </span>
        </span>
        {!manual && <IconCheck size={14} className="text-text-2" />}
      </button>
      <div className="mx-1 mt-1.5 mb-0.5 border-t border-line pt-1.5">
        <input
          value={note}
          maxLength={inputLimit("status", me.kind)}
          aria-label={t("webProjects.healthNotePlaceholder")}
          placeholder={t("webProjects.healthNotePlaceholder")}
          onChange={(event) => setNote(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && note.trim()) {
              event.preventDefault();
              save(undefined);
            }
          }}
          className="well h-9 w-full rounded-[10px] px-2.5 text-meta text-text outline-none placeholder:text-text-3 focus:shadow-[inset_0_0_0_1.5px_var(--color-strom)] pointer-coarse:h-11 pointer-coarse:text-[16px]"
        />
      </div>
    </Popover>
  );
}
