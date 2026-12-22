import type { Translate } from "@zack/i18n";
import type { Project, TaskCard } from "./model";
import type { TaskSection } from "./TaskList";

/** The groups that start closed. */
export type Fold = "backlog" | "drafts" | "done";

/** Whom each task holds up: how many open tasks wait for it. */
export function holdsUp(tasks: readonly TaskCard[]) {
  const count = new Map<number, number>();
  for (const task of tasks)
    for (const num of task.blockedBy ?? [])
      count.set(num, (count.get(num) ?? 0) + 1);
  return count;
}

const stuck = (task: TaskCard) => !!task.blocker || !!task.blockedBy?.length;

/**
 * Everybody's work by where it stands. What waits for you comes first, in the
 * pile's order, whatever its status; the rest follows by status, and what is
 * not up yet (backlog, drafts) or over (done today) starts folded.
 */
export function byState(
  tasks: TaskCard[],
  asked: ReadonlyMap<number, unknown>,
  done: TaskCard[],
  open: ReadonlySet<Fold>,
  toggle: (fold: Fold) => void,
  t: Translate,
): TaskSection[] {
  const place = new Map([...asked.keys()].map((num, index) => [num, index]));
  const needs = tasks
    .filter((task) => place.has(task.num))
    .toSorted((a, b) => (place.get(a.num) ?? 0) - (place.get(b.num) ?? 0));
  const rest = tasks.filter((task) => !place.has(task.num));
  const active = rest.filter((task) => task.status !== "draft");
  const ready = active.filter(
    (task) => task.status !== "backlog" && !stuck(task),
  );
  const fold = (id: Fold, label: string, list: TaskCard[]): TaskSection => ({
    id,
    label,
    tasks: open.has(id) ? list : [],
    fold: {
      count: list.length,
      open: open.has(id),
      toggle: () => toggle(id),
    },
  });
  return [
    { id: "needs", label: t("desks.needsYou"), tasks: needs, tone: "needs" },
    {
      id: "doing",
      label: t("labels.statusDoing"),
      tasks: ready.filter((task) => task.status === "doing"),
    },
    {
      id: "review",
      label: t("labels.statusReview"),
      tasks: ready.filter((task) => task.status === "review"),
    },
    {
      id: "todo",
      label: t("labels.statusTodo"),
      tasks: ready.filter((task) => task.status === "todo"),
    },
    {
      id: "waits",
      label: t("desks.waitingGroup"),
      tasks: active.filter((task) => task.status !== "backlog" && stuck(task)),
    },
    fold(
      "backlog",
      t("labels.statusBacklog"),
      active.filter((task) => task.status === "backlog"),
    ),
    fold(
      "drafts",
      t("desks.drafts"),
      rest.filter((task) => task.status === "draft"),
    ),
    fold("done", t("desks.doneToday"), done),
  ];
}

/** The same work by project; what is not up yet stays out. */
export function byProject(
  tasks: TaskCard[],
  projects: readonly Project[],
  t: Translate,
): TaskSection[] {
  const active = tasks.filter(
    (task) => task.status !== "draft" && task.status !== "backlog",
  );
  return [
    ...projects.map((project) => ({
      id: `project-${project.slug}`,
      label: project.name,
      tasks: active.filter((task) => task.project === project.slug),
    })),
    {
      id: "project-none",
      label: t("desks.noProject"),
      tasks: active.filter((task) => !task.project),
    },
  ];
}
