import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { cardOrder, compareCards, waitingCards } from "@zack/core/inbox-cards";
import {
  type ReactNode,
  useCallback,
  useMemo,
  useSyncExternalStore,
} from "react";
import { useT } from "../i18n";
import type { InboxItem } from "../inbox/model";
import { useBringUp } from "../inbox/Pile";
import { opQuery } from "../lib/api";
import { useClassic } from "../settings/view";
import { shellQueries, useActors, useProjects } from "../shell/data";
import { FirstSteps } from "../shell/FirstSteps";
import { useNewTask } from "../shell/new-task";
import { PageHeader, pageColumn } from "../shell/PageHeader";
import { useAllTasks } from "../shell/start";
import { openWorkQuery, seatName } from "../team/use-desks";
import {
  IconAll,
  IconBoard,
  IconChevron,
  IconClose,
  IconFolder,
  IconPlus,
  IconTable,
  IconToday,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { Menu } from "../ui/Menu";
import { isoDate, type TaskCard } from "./model";
import { byProject, byState, type Fold, holdsUp } from "./start-groups";
import { TaskList } from "./TaskList";

/** Everybody's finished work, newest first; only today's is shown. */
const finishedQuery = opQuery("task.list", { statuses: ["done"], limit: 100 });

const FOLDS = "zack.start.open";
const GROUPING = "zack.start.by";

const kept = new Map<string, string>();
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

/**
 * A choice this browser keeps; without storage it holds for the visit. The
 * server draws `initial`, and so does the first paint.
 */
function useKept(key: string, initial: string) {
  const value = useSyncExternalStore(
    subscribe,
    () => {
      try {
        return kept.get(key) ?? localStorage.getItem(key) ?? initial;
      } catch {
        return initial;
      }
    },
    () => initial,
  );
  const keep = useCallback(
    (next: string) => {
      kept.set(key, next);
      try {
        localStorage.setItem(key, next);
      } catch {
        // Not remembered this time.
      }
      for (const listener of listeners) listener();
    },
    [key],
  );
  return [value, keep] as const;
}

/** Which day it is here; unknown on the server, whose zone may differ. */
const useToday = () =>
  useSyncExternalStore(
    subscribe,
    () => isoDate(new Date()),
    () => null,
  );

/** The tasks behind the cards that wait for me, in the pile's order. */
function useAsked() {
  const { data: inbox } = useQuery(shellQueries.inbox);
  return useMemo(() => {
    const cards = waitingCards<InboxItem>(inbox ?? [])
      .map((card) => ({ card, order: cardOrder(card) }))
      .toSorted((a, b) => compareCards(a.order, b.order));
    // One task can have several cards; the first one opens it.
    const asked = new Map<number, string | undefined>();
    for (const { card } of cards)
      for (const row of card.rows)
        if (row.task != null && !asked.has(row.task))
          asked.set(row.task, row.requestId ?? undefined);
    return asked;
  }, [inbox]);
}

/**
 * The start: everybody's open work in one calm list, what waits for you on
 * top. Beside it lies the pile (`inbox/Pile.tsx`), so the question and the
 * task it is about are on one screen. A click on such a task brings its card
 * up. `who` narrows the list to one desk.
 */
export function Start({
  who: requested,
  keyboard = true,
}: {
  who?: string;
  /** False where the pile is the page: the arrows are its own. */
  keyboard?: boolean;
}) {
  const t = useT();
  const navigate = useNavigate();
  const bringUp = useBringUp();
  const everybody = useAllTasks();
  const { data: all = [] } = useQuery(openWorkQuery);
  const { data: finished = [] } = useQuery(finishedQuery);
  const { byHandle } = useActors();
  const projects = useProjects();
  const asked = useAsked();
  const [by, setBy] = useKept(GROUPING, "state");
  const [folds, setFolds] = useKept(FOLDS, "");
  const today = useToday();
  const person = requested ? byHandle.get(requested) : undefined;
  const who = person?.handle ?? requested;
  const sections = useMemo(() => {
    const mine = (task: TaskCard) => !who || task.assignee === who;
    const tasks = all.filter(mine);
    if (by === "project" && !who) return byProject(tasks, projects.list, t);
    const open = new Set(folds.split(" ").filter(Boolean) as Fold[]);
    return byState(
      tasks,
      asked,
      finished.filter(
        (task) =>
          today && mine(task) && isoDate(new Date(task.updatedAt)) === today,
      ),
      open,
      (fold) => {
        const next = new Set(open);
        if (!next.delete(fold)) next.add(fold);
        setFolds([...next].join(" "));
      },
      t,
    );
  }, [all, finished, today, asked, who, by, folds, projects.list, t, setFolds]);
  const holds = useMemo(() => holdsUp(all), [all]);
  return (
    <Frame>
      <div className="flex items-center gap-2">
        <NewTaskLine />
        {who ? (
          <Link
            {...everybody}
            className={quietButton}
            aria-label={t("desks.showAll")}
            title={t("desks.showAll")}
          >
            {t("desks.onlyTasksOf", {
              name: person ? seatName(person) : who,
            })}
            <IconClose size={12} />
          </Link>
        ) : (
          <Menu
            align="end"
            trigger={
              <button type="button" className={quietButton}>
                {t(by === "project" ? "desks.byProject" : "desks.byState")}
                <IconChevron size={11} className="rotate-90" />
              </button>
            }
            items={[
              {
                label: t("desks.byState"),
                icon: <IconAll size={15} />,
                onSelect: () => setBy("state"),
              },
              {
                label: t("desks.byProject"),
                icon: <IconFolder size={15} />,
                onSelect: () => setBy("project"),
              },
              "separator",
              {
                label: t("nav.today"),
                icon: <IconToday size={15} />,
                shortcut: "nav.heute",
                onSelect: () =>
                  void navigate({ to: "/", search: { heute: true } }),
              },
              {
                label: t("webViews.viewBoard"),
                icon: <IconBoard size={15} />,
                shortcut: "alle.board",
                onSelect: () =>
                  void navigate({ to: "/alle", search: { ansicht: "board" } }),
              },
              {
                label: t("webViews.viewTable"),
                icon: <IconTable size={15} />,
                shortcut: "alle.table",
                onSelect: () =>
                  void navigate({ to: "/alle", search: { ansicht: "table" } }),
              },
              {
                label: t("desks.filters"),
                icon: <IconAll size={15} />,
                shortcut: "alle.list",
                onSelect: () =>
                  void navigate({ to: "/alle", search: { ansicht: "list" } }),
              },
            ]}
          />
        )}
      </div>
      <FirstSteps />
      <TaskList
        sections={sections}
        keyboard={keyboard}
        empty={t("desks.nothingOpen")}
        emptyHint={person ? undefined : t("webRoutes.allEmptyHint")}
        hideProject={by === "project" && !who}
        facts={(task) => ({
          needsYou: asked.has(task.num),
          holds: holds.get(task.num),
        })}
        onOpenTask={(task) => {
          const request = asked.get(task.num);
          if (!request) return false;
          bringUp(request);
          return true;
        }}
      />
    </Frame>
  );
}

/**
 * The new design's list needs no headline: its tab in the bar is lit. One
 * element in both, so a switch keeps the list and how far it was scrolled.
 */
function Frame({ children }: { children: ReactNode }) {
  const t = useT();
  const classic = useClassic();
  return (
    <div className={classic ? pageColumn : "px-[22px] pt-1 pb-8 max-md:px-4"}>
      {classic ? (
        <PageHeader title={t("nav.tasks")} meta={t("nav.allHint")} />
      ) : (
        <h1 className="sr-only">{t("nav.tasks")}</h1>
      )}
      <div>{children}</div>
    </div>
  );
}

const quietButton =
  "press touch-hit flex h-9 shrink-0 items-center gap-1.5 rounded-[12px] px-2.5 text-[14px] font-medium text-text-2 outline-none transition-[background-color,color] duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid data-[popup-open]:bg-fill-1 data-[popup-open]:text-text";

/** The list's first line: one click (or C) and the composer is open. */
function NewTaskLine() {
  const t = useT();
  const newTask = useNewTask();
  return (
    <button
      type="button"
      onClick={() => newTask()}
      className="group -ml-2 flex h-11 min-w-0 flex-1 items-center gap-[13px] rounded-[12px] px-2 text-left text-text-2 outline-none transition-[color] duration-150 hover-fine:text-text focus-visible:outline-solid"
    >
      <IconPlus size={18} strokeWidth={1.6} className="shrink-0" />
      <span className="min-w-0 truncate">{t("desks.newTask")}</span>
      <Kbd
        shortcut="newTask"
        className="opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-visible:opacity-100"
      />
    </button>
  );
}
