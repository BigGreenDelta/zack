import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { compareText } from "@zack/i18n";
import { useEffect, useMemo, useRef, useState } from "react";
import { InvitationsDialog } from "../access/Invitations";
import { useRights } from "../groups/rights";
import { useLanguage, useT } from "../i18n";
import { opQuery } from "../lib/api";
import { useAreaOn } from "../shell/areas";
import { useActors, useMe, useProjects } from "../shell/data";
import { PageColumn, PageHeader } from "../shell/PageHeader";
import { useOpenTask } from "../shell/shell-state";
import { TeamRuns } from "../tasks/AgentRuns";
import { useTaskKeyLookup } from "../tasks/key-index";
import { blockerText } from "../tasks/labels";
import type { Actor, TaskCard, TaskFilter } from "../tasks/model";
import { usePanelStep } from "../tasks/panel-step";
import { useTasks } from "../tasks/queries";
import {
  bindTaskDrag,
  dropClass,
  type TaskDrop,
  useTaskDrop,
} from "../tasks/task-drag";
import {
  SelectionContext,
  useListSelection,
  useTaskSelection,
} from "../tasks/useTaskSelection";
import { useTimeSettings } from "../time/actions";
import { clockTime } from "../time/model";
import { Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconAgent, IconChevron, IconClock, IconPlus } from "../ui/icons";
import { TeamTabs } from "./TeamTabs";

const open: TaskFilter = {
  statuses: ["backlog", "todo", "doing", "review"],
  limit: 500,
};
/** An open row lists this many tasks to do next; the rest is a link to Alle. */
const NEXT = 3;

type Work = {
  doing: TaskCard[];
  next: TaskCard[];
  blocked: TaskCard[];
  review: TaskCard[];
  open: number;
  backlog: number;
};

const isBlocked = (task: TaskCard) =>
  !!task.blocker || !!task.blockedBy?.length;

function workOf(tasks: TaskCard[]): Work {
  const active = tasks.filter((t) => t.status !== "backlog");
  return {
    doing: active.filter((t) => t.status === "doing" && !isBlocked(t)),
    next: active.filter((t) => t.status === "todo" && !isBlocked(t)),
    blocked: active.filter(isBlocked),
    review: active.filter((t) => t.status === "review" && !isBlocked(t)),
    open: active.length,
    backlog: tasks.length - active.length,
  };
}

const personDrop = (actor: Actor): TaskDrop => ({
  kind: "person",
  handle: actor.handle,
  name: actor.kind === "agent" ? actor.handle : actor.name,
  agent: actor.kind === "agent",
});

/** Whose timer runs right now, by handle (only with the time area on). */
function useRunningTimers() {
  const on = useAreaOn("time");
  const { data } = useQuery({
    ...opQuery("time.active", {}),
    enabled: on,
  });
  return useMemo(
    () => new Set(on ? (data ?? []).map((row) => row.person.handle) : []),
    [data, on],
  );
}

/**
 * Who is doing what right now: one calm row per person. A row opens to
 * their tasks and their agents. A task dropped on a person (or an agent's
 * line) is assigned to them.
 */
export function Team() {
  const t = useT();
  const language = useLanguage();
  const { tasks } = useTasks(open);
  const actors = useActors();
  const me = useMe();
  const timers = useRunningTimers();
  const [inviting, setInviting] = useState(false);
  const byActor = useMemo(() => {
    const map = new Map<string, TaskCard[]>();
    for (const task of tasks)
      if (task.assignee)
        map.set(task.assignee, [...(map.get(task.assignee) ?? []), task]);
    return map;
  }, [tasks]);
  const [active, setActive] = useState<string | null>(null);
  // Your own row starts open: it is the one you look at most.
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(
    () => new Set([me.id]),
  );
  const toggle = (id: string) =>
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  const people = [...actors.humans].sort(
    (a, b) =>
      Number(b.handle === me.handle) - Number(a.handle === me.handle) ||
      Number(b.role === "owner") - Number(a.role === "owner") ||
      compareText(language, a.name, b.name),
  );
  const ownerless = actors.agents.filter(
    (agent) => !people.some((person) => person.id === agent.ownerId),
  );
  const unassigned = tasks.filter(
    (item) => !item.assignee && item.status !== "backlog",
  );
  const doingCount = tasks.filter(
    (item) => item.status === "doing" && !isBlocked(item),
  ).length;
  const blockedCount = tasks.filter(
    (item) => isBlocked(item) && item.status !== "backlog",
  ).length;
  const reviewCount = tasks.filter((item) => item.status === "review").length;
  const canInvite = me.role === "owner" && me.kind === "human";
  const summary = [
    t("webRoutes.teamDoingCount", { count: doingCount }),
    blockedCount > 0 &&
      t("webRoutes.teamBlockedCount", { count: blockedCount }),
    reviewCount > 0 && t("webRoutes.teamReviewCount", { count: reviewCount }),
  ].filter(Boolean);

  const row = (person: Actor, agents: Actor[]) => (
    <PersonRow
      key={person.id}
      active={active === person.id}
      activate={() => setActive(person.id)}
      expanded={expanded.has(person.id)}
      onToggle={() => toggle(person.id)}
      person={person}
      me={person.handle === me.handle}
      timer={timers.has(person.handle)}
      work={workOf(byActor.get(person.handle) ?? [])}
      agents={agents.map((agent) => ({
        agent,
        work: workOf(byActor.get(agent.handle) ?? []),
      }))}
    />
  );

  return (
    <PageColumn>
      <PageHeader
        title={t("nav.team")}
        tabs={<TeamTabs value="leute" />}
        actions={
          canInvite && (
            <Button
              variant="secondary"
              icon={<IconPlus />}
              onClick={() => setInviting(true)}
            >
              {t("webAccess.inviteButton")}
            </Button>
          )
        }
        meta={<span className="tabular">{summary.join(" · ")}</span>}
      />
      <TeamRuns />
      <ul
        aria-label={t("labels.people")}
        className="flex flex-col border-t border-line"
      >
        {people.map((person) =>
          row(
            person,
            actors.agents.filter((agent) => agent.ownerId === person.id),
          ),
        )}
        {ownerless.map((agent) => row(agent, []))}
      </ul>
      {unassigned.length > 0 && (
        <Unassigned
          tasks={unassigned}
          expanded={expanded.has("__unassigned")}
          onToggle={() => toggle("__unassigned")}
        />
      )}
      {canInvite && (
        <InvitationsDialog open={inviting} onOpenChange={setInviting} />
      )}
    </PageColumn>
  );
}

/** "2 in Arbeit · 1 blockiert · 4 offen": the load, in one muted line. */
function workload(t: ReturnType<typeof useT>, work: Work) {
  return [
    work.doing.length > 0 &&
      t("webRoutes.teamDoingCount", { count: work.doing.length }),
    work.blocked.length > 0 &&
      t("webRoutes.teamBlockedCount", { count: work.blocked.length }),
    t("webProjects.openCount", { count: work.open }),
  ]
    .filter(Boolean)
    .join(" · ");
}

const rowButton =
  "group/person relative flex min-h-14 w-full items-center gap-3 px-2 py-2 text-left outline-none transition-colors duration-150 hover-fine:bg-fill-1 focus-visible:outline-solid max-sm:min-h-[60px]";

function PersonRow({
  active,
  activate,
  expanded,
  onToggle,
  person,
  me,
  timer,
  work,
  agents,
}: {
  active: boolean;
  activate: () => void;
  expanded: boolean;
  onToggle: () => void;
  person: Actor;
  me: boolean;
  timer: boolean;
  work: Work;
  agents: { agent: Actor; work: Work }[];
}) {
  const t = useT();
  const agent = person.kind === "agent";
  const next = work.next.slice(0, NEXT);
  const rows = expanded
    ? [
        ...work.doing,
        ...work.blocked,
        ...work.review,
        ...next,
        ...agents.flatMap(
          ({ work }) => work.doing[0] ?? work.blocked[0] ?? work.next[0] ?? [],
        ),
      ]
    : [];
  const [cursor, setCursor] = useState<number | null>(null);
  const multi = useTaskSelection(
    rows,
    cursor,
    (num) => {
      setCursor(num);
      document.querySelector<HTMLElement>(`[data-team-task="${num}"]`)?.focus();
    },
    active,
    person.id,
  );
  usePanelStep(
    rows.map((task) => task.num),
    { enabled: active, onStep: setCursor },
  );
  const drop = useTaskDrop(personDrop(person));
  const name = agent ? person.handle : person.name;
  const listId = `team-${person.id}`;
  const quiet = !agent && !person.signedIn;
  return (
    <SelectionContext.Provider value={multi}>
      <li
        onFocus={(event) => {
          activate();
          const num =
            event.target.closest<HTMLElement>("[data-team-task]")?.dataset
              .teamTask;
          if (num) setCursor(Number(num));
        }}
        aria-label={name}
        className="border-b border-line"
      >
        <div
          ref={drop.ref}
          className={cx(
            "-mx-2 rounded-[12px] transition-[background-color,box-shadow] duration-150",
            dropClass[drop.phase],
          )}
        >
          <button
            type="button"
            aria-expanded={expanded}
            aria-controls={listId}
            onClick={onToggle}
            className={cx(rowButton, "rounded-[12px]")}
          >
            {person.kind === "agent" ? (
              <AgentMark size="md" />
            ) : (
              <Avatar actor={person} size="md" me={me} />
            )}
            <span className="flex min-w-0 flex-1 flex-col gap-0.5 sm:flex-row sm:items-center sm:gap-2">
              <span className="flex min-w-0 items-center gap-2">
                <span
                  className={cx(
                    "truncate text-body font-semibold",
                    agent && "font-mono text-[14px] font-medium",
                    quiet ? "text-text-2" : "text-text",
                  )}
                >
                  {name}
                </span>
                {person.role === "owner" && !agent && (
                  <span className="shrink-0 text-meta text-text-3">
                    {t("webRoutes.teamOwner")}
                  </span>
                )}
                {timer && (
                  <span
                    role="img"
                    aria-label={t("webTime.timerLaeuft")}
                    title={t("webTime.timerLaeuft")}
                    className="flex shrink-0 items-center text-strom-ink"
                  >
                    <IconClock size={13} />
                  </span>
                )}
              </span>
              <span className="tabular truncate text-meta text-text-2 sm:ml-auto">
                {quiet ? t("webRoutes.teamNotSignedIn") : workload(t, work)}
              </span>
            </span>
            {agents.length > 0 && (
              <span className="tabular flex shrink-0 items-center gap-1 rounded-full bg-fill-1 px-2 py-0.5 text-[12.5px] font-medium text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] max-sm:hidden">
                <IconAgent size={11} className="opacity-80" />
                {t("webRoutes.teamAgentCount", { count: agents.length })}
              </span>
            )}
            <IconChevron
              size={12}
              className={cx(
                "shrink-0 text-text-3 transition-transform duration-150 ease-[var(--ease-out)] motion-reduce:transition-none",
                expanded && "rotate-90",
              )}
            />
          </button>
        </div>
        {expanded && (
          <div
            id={listId}
            className="flex flex-col gap-3 pt-1 pb-4 pl-[42px] max-sm:pl-0"
          >
            <EnabledPersonTimer handle={person.handle} />
            <TaskGroup label={t("webRoutes.teamNow")} tasks={work.doing} />
            <TaskGroup
              label={t("webViews.blocked")}
              tasks={work.blocked}
              tone="warn"
            />
            <TaskGroup label={t("labels.statusReview")} tasks={work.review} />
            <TaskGroup
              label={t("webRoutes.teamNext")}
              tasks={next}
              more={
                work.next.length > NEXT
                  ? { count: work.next.length - NEXT, handle: person.handle }
                  : undefined
              }
            />
            {work.open === 0 && (
              <p className="text-meta text-text-2">
                {agent
                  ? t("webRoutes.teamWaitingForWork")
                  : t("webProjects.noneOpen")}
              </p>
            )}
            {agents.length > 0 && (
              <ul
                aria-label={t("labels.agents")}
                className="flex flex-col border-t border-line pt-2"
              >
                {agents.map(({ agent: bot, work: botWork }) => (
                  <AgentLine key={bot.id} agent={bot} work={botWork} />
                ))}
              </ul>
            )}
            <Link
              to="/alle"
              search={{ wer: person.handle }}
              className="touch-hit -ml-2 self-start rounded-control px-2 py-1 text-meta font-medium text-text-2 outline-none transition-colors duration-150 hover-fine:text-text focus-visible:outline-solid"
            >
              {t("webRoutes.teamAllTasks", { name })}
            </Link>
          </div>
        )}
      </li>
      {active && multi.bar}
    </SelectionContext.Provider>
  );
}

/** An agent under its owner: what it works on now, or what comes next. */
/**
 * An agent's mark on this page: the same calm, monochrome spark plate the
 * Verlauf shows, instead of a colourful ring that competes with people.
 */
function AgentMark({ size }: { size: "xs" | "md" }) {
  return (
    <span
      aria-hidden="true"
      className={cx(
        "flex shrink-0 items-center justify-center bg-fill-2 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)]",
        size === "md" ? "size-[30px] rounded-[9px]" : "size-5 rounded-[6px]",
      )}
    >
      <IconAgent size={size === "md" ? 15 : 11} />
    </span>
  );
}

function AgentLine({ agent, work }: { agent: Actor; work: Work }) {
  const t = useT();
  const now = work.doing[0] ?? work.blocked[0] ?? work.next[0];
  const drop = useTaskDrop(personDrop(agent));
  return (
    <li
      ref={drop.ref}
      className={cx(
        "-mx-2 flex flex-col rounded-[10px] px-2 py-1.5 transition-[background-color,box-shadow] duration-150",
        dropClass[drop.phase],
      )}
    >
      <div className="flex min-h-7 items-center gap-2.5">
        <AgentMark size="xs" />
        <Link
          to="/alle"
          search={{ wer: agent.handle }}
          className="min-w-0 flex-1 truncate rounded-[6px] font-mono text-[13.5px] font-medium text-text outline-none pointer-coarse:-my-3 pointer-coarse:py-3 hover-fine:underline focus-visible:outline-solid"
        >
          {agent.handle}
        </Link>
        <span className="tabular shrink-0 text-meta text-text-2">
          {workload(t, work)}
        </span>
      </div>
      {now ? (
        <div className="pl-[30px]">
          <TaskLine
            task={now}
            prefix={
              work.doing[0] === now
                ? t("webRoutes.teamNow")
                : work.blocked[0] === now
                  ? t("webViews.blocked")
                  : t("webRoutes.teamNext")
            }
            tone={isBlocked(now) ? "warn" : undefined}
          />
        </div>
      ) : (
        <p className="pl-[30px] text-meta text-text-2">
          {t("webRoutes.teamWaitingForWork")}
        </p>
      )}
    </li>
  );
}

/** Open work nobody holds: one quiet row at the end that folds open. */
function Unassigned({
  tasks,
  expanded,
  onToggle,
}: {
  tasks: TaskCard[];
  expanded: boolean;
  onToggle: () => void;
}) {
  const t = useT();
  const [cursor, setCursor] = useState<number | null>(null);
  const multi = useTaskSelection(
    expanded ? tasks : [],
    cursor,
    (num) => {
      setCursor(num);
      document.querySelector<HTMLElement>(`[data-team-task="${num}"]`)?.focus();
    },
    expanded,
    "__unassigned",
  );
  return (
    <SelectionContext.Provider value={multi}>
      <section className="mt-6">
        <button
          type="button"
          aria-expanded={expanded}
          aria-controls="team-unassigned"
          onClick={onToggle}
          className="-mx-2 flex h-10 w-[calc(100%+16px)] items-center gap-2 rounded-[10px] px-2 text-left text-meta font-medium text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid pointer-coarse:h-11"
        >
          <IconChevron
            size={11}
            className={cx(
              "shrink-0 transition-transform duration-150 ease-[var(--ease-out)] motion-reduce:transition-none",
              expanded && "rotate-90",
            )}
          />
          {t("webRoutes.teamUnassigned")}
          <span className="tabular text-text-3">{tasks.length}</span>
        </button>
        {expanded && (
          <ul id="team-unassigned" className="flex flex-col pl-5">
            {tasks.map((task) => (
              <li key={task.num}>
                <TaskLine
                  task={task}
                  tone={isBlocked(task) ? "warn" : undefined}
                />
              </li>
            ))}
          </ul>
        )}
      </section>
      {expanded && multi.bar}
    </SelectionContext.Provider>
  );
}

function TaskGroup({
  label,
  tasks,
  tone,
  more,
}: {
  label: string;
  tasks: TaskCard[];
  tone?: "warn";
  more?: { count: number; handle: string };
}) {
  const t = useT();
  if (!tasks.length) return null;
  return (
    <div>
      <h3
        className={cx(
          "pb-0.5 text-[12.5px] font-medium",
          tone === "warn" ? "text-bernstein" : "text-text-3",
        )}
      >
        {label}
      </h3>
      <ul className="flex flex-col">
        {tasks.map((task) => (
          <li key={task.num}>
            <TaskLine task={task} tone={tone} />
          </li>
        ))}
      </ul>
      {more && (
        <Link
          to="/alle"
          search={{ wer: more.handle, status: "todo" }}
          className="touch-hit -ml-2 inline-block rounded-control px-2 py-1 text-meta font-medium text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid"
        >
          {t("webRoutes.teamMore", { count: more.count })}
        </Link>
      )}
    </div>
  );
}

function TaskLine({
  task,
  tone,
  prefix,
}: {
  task: TaskCard;
  tone?: "warn";
  prefix?: string;
}) {
  const keyFor = useTaskKeyLookup(!!task.blockedBy?.length);
  const t = useT();
  const multi = useListSelection();
  const openTask = useOpenTask();
  const projects = useProjects();
  const me = useMe();
  const ref = useRef<HTMLButtonElement>(null);
  const lifts = useRights().mayEdit(task.project) && me.kind === "human";
  useEffect(() => {
    if (ref.current && lifts)
      return bindTaskDrag(ref.current, task, {
        current: multi?.current,
        members: multi?.ids.has(task.num) ? multi.selected : undefined,
      });
  }, [task, lifts, multi]);
  const project = task.project ? projects.bySlug.get(task.project) : undefined;
  const blocker = blockerText(t, task, keyFor);
  return (
    <button
      ref={ref}
      type="button"
      data-team-task={task.num}
      aria-pressed={multi?.ids.has(task.num)}
      onContextMenu={(event) => multi?.contextMenu(event, task.num)}
      onClick={(event) => {
        if (!multi?.click(event, task.num)) openTask(task.num);
      }}
      className="press aria-pressed:bg-fill-2 group relative -mx-2 flex w-[calc(100%+16px)] min-w-0 flex-col rounded-[8px] px-2 py-[6px] text-left outline-none transition-colors duration-150 hover-fine:bg-fill-1 focus-visible:outline-solid pointer-coarse:py-2.5"
    >
      <span className="flex w-full min-w-0 items-center gap-2">
        {task.priority === "high" && !blocker && (
          <span
            role="img"
            aria-label={t("webViews.highPriority")}
            className="edge-glut h-3.5 w-[3px] shrink-0 rounded-full"
          />
        )}
        {prefix && (
          <span className="shrink-0 text-meta text-text-2">{prefix}</span>
        )}
        <span className="min-w-0 flex-1 truncate text-[14.5px] text-text max-sm:line-clamp-2 max-sm:whitespace-normal">
          {task.title}
        </span>
        {project && (
          <span className="flex max-w-[38%] shrink-0 items-center gap-1.5 text-meta text-text-2 max-sm:hidden">
            <Bead hue={projects.hue(project.slug)} />
            <span className="truncate">{project.name}</span>
          </span>
        )}
      </span>
      {blocker && tone === "warn" && (
        <span className="truncate text-meta text-bernstein max-sm:whitespace-normal">
          {blocker}
        </span>
      )}
    </button>
  );
}

function EnabledPersonTimer({ handle }: { handle: string }) {
  return useAreaOn("time") ? <PersonTimer handle={handle} /> : null;
}

/** What someone tracks time on right now. */
function PersonTimer({ handle }: { handle: string }) {
  const t = useT();
  const entry = useQuery(opQuery("time.active", {})).data?.find(
    (row) => row.person.handle === handle,
  );
  const openTask = useOpenTask();
  const { zone } = useTimeSettings();
  if (!entry) return null;
  return (
    <div className="flex items-center justify-between gap-2 rounded-card bg-strom/10 px-3 py-2 text-meta">
      <span className="flex min-w-0 items-center gap-2 text-strom">
        <IconClock size={14} />
        {entry.task ? (
          <button
            type="button"
            className="truncate text-left"
            onClick={() => openTask(entry.task?.num ?? 0)}
          >
            {entry.task.title}
          </button>
        ) : (
          <span className="truncate">
            {entry.project?.name ?? t("webTime.timerLaeuft")}
          </span>
        )}
      </span>
      <span className="shrink-0 text-text-2">
        {t("webTime.seit")} {clockTime(entry.startedAt, zone)}
      </span>
    </div>
  );
}
