import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { useRights } from "../groups/rights";
import { useFormat, useT } from "../i18n";
import { ideaId } from "../ideas/model";
import { useIdeas } from "../ideas/queries";
import { opQuery } from "../lib/api";
import type { Project } from "../tasks/model";
import { useTimeSettings } from "../time/actions";
import { duration, localDate } from "../time/model";
import { ProjectForm } from "../time/TimeSettings";
import { CapacityBar } from "../time/ui";
import { Dialog } from "../ui/Dialog";

/**
 * The project's time settings (client, billing default, budget). Reached from
 * the budget line when there is one and from the project's ⋯ menu always, so
 * a project without time or budget can still get its first one.
 */
export function ProjectTimeDialog({
  project,
  open,
  onOpenChange,
}: {
  project: Project;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const t = useT();
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("webProjects.timeSettingsTitle")}
    >
      {open && (
        <div className="p-5">
          <ProjectForm project={project} onDone={() => onOpenChange(false)} />
        </div>
      )}
    </Dialog>
  );
}

/**
 * Time and budget of a project in the quiet line under the status, with a
 * short bar when a budget is set. Nothing is shown for a project without
 * tracked time and without a budget, and money only for projects that are
 * billed (an internal product has no price to show). A click opens the
 * project's time settings.
 */
export function ProjectBudget({ project }: { project: Project }) {
  const t = useT();
  const format = useFormat();
  const { zone } = useTimeSettings();
  const [open, setOpen] = useState(false);
  const rights = useRights();
  const time = useQuery(
    opQuery("time.report", {
      from: "2000-01-01",
      to: localDate(new Date(), zone),
      projects: [project.slug],
      groupBy: ["project"],
      finishedOnly: true,
    }),
  ).data;
  const seconds = time?.totals.seconds ?? 0;
  const budget = project.budgetMinutes;
  const cents = time?.totals.amountCents;
  const showMoney = cents !== undefined && (project.billable || cents !== 0);
  if (!seconds && budget == null) return null;
  const mayAdmin = rights.mayAdmin(project);
  return (
    <>
      <button
        type="button"
        data-own-enter
        disabled={!mayAdmin}
        onClick={() => setOpen(true)}
        title={mayAdmin ? t("webProjects.timeSettingsHint") : undefined}
        className="press tabular flex min-h-9 flex-wrap items-center gap-x-3 rounded-lg text-left text-meta text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-10"
      >
        <span>
          {t("nav.time")}{" "}
          <span className="font-medium text-text">{duration(seconds)}</span>
          {budget != null &&
            ` ${t("webProjects.ofBudgetHours", { duration: duration(budget * 60) })}`}
        </span>
        {budget != null && (
          <span className="w-16 max-sm:hidden">
            <CapacityBar seconds={seconds} capacity={budget * 60} />
          </span>
        )}
        {showMoney && <span>{format.money(cents, time?.totals.currency)}</span>}
      </button>
      <ProjectTimeDialog project={project} open={open} onOpenChange={setOpen} />
    </>
  );
}

/** Where the project came from, if it began as an idea. */
export function ProjectOrigin({ slug }: { slug: string }) {
  const t = useT();
  const { data: ideas = [] } = useIdeas({ project: slug });
  if (!ideas.length) return null;
  return ideas.map((idea) => (
    <Link
      key={idea.id}
      to="/ideen/$ref"
      params={{ ref: ideaId(idea.num) }}
      data-own-enter
      title={idea.title}
      className="press flex min-h-9 items-center gap-1 rounded-lg text-meta text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-10"
    >
      {t("webProjects.fromIdea")} {ideaId(idea.num)}
      <span className="sr-only">{idea.title}</span>
    </Link>
  ));
}
