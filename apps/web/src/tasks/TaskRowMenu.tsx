import { errorText } from "../lib/api";
import { useShell } from "../shell/shell-state";
import { useTimer } from "../time/Timer";
import { Button } from "../ui/Button";
import {
  IconBacklog,
  IconBlock,
  IconCalendar,
  IconCheck,
  IconClock,
  IconMore,
  IconPause,
  IconPlay,
  IconToday,
  IconTrash,
  IconUser,
} from "../ui/icons";
import { Menu, type MenuEntry } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { useTaskActions } from "./actions";
import { nextPlanDay, type TaskCard } from "./model";
import { requestBlocker } from "./TaskPanel";

/**
 * The unified row menu across Heute, Alle, Backlog and Projekte:
 * day planning (separate from deadline), status, assignee, timer and trash.
 * Touch targets stay >= 44 px on phones and touch devices.
 */
export function TaskRowMenu({
  task,
  onOpen,
  extra,
}: {
  task: TaskCard;
  onOpen: (task: TaskCard) => void;
  extra?: MenuEntry;
}) {
  const actions = useTaskActions();
  const shell = useShell();
  const timer = useTimer();
  const draft = task.status === "draft";
  const closed = task.status === "done" || task.status === "trash";
  const backlog = task.status === "backlog";
  const myTimer = timer?.entry?.task?.num === task.num;
  const canTime = !!timer && (myTimer || (!!task.project && !draft && !closed));
  const quickPlan = nextPlanDay();

  const items: MenuEntry[] = draft
    ? [
        {
          label: "Freigeben",
          icon: <IconCheck size={14} />,
          shortcut: "task.assign",
          onSelect: () => actions.approve(task),
        },
        {
          label: "Verwerfen",
          icon: <IconTrash size={14} />,
          shortcut: "task.done",
          tone: "danger",
          onSelect: () => actions.reject(task),
        },
      ]
    : task.status === "trash"
      ? [
          {
            label: "Öffnen & zurückholen",
            icon: <IconMore size={14} />,
            onSelect: () => onOpen(task),
          },
        ]
      : [
          ...(backlog
            ? [
                {
                  label: "In Heute holen",
                  icon: <IconToday size={14} />,
                  shortcut: "task.today" as const,
                  onSelect: () =>
                    actions.setStatus(task, "todo", "In Heute geholt"),
                },
              ]
            : []),
          ...(!closed
            ? [
                {
                  label: task.status === "doing" ? "Pausieren" : "Starten",
                  icon:
                    task.status === "doing" ? (
                      <IconPause size={14} />
                    ) : (
                      <IconPlay size={14} />
                    ),
                  shortcut: "task.start" as const,
                  onSelect: () => actions.toggleStart(task),
                },
                {
                  label: quickPlan.label,
                  icon: <IconToday size={14} />,
                  disabled: task.plannedOn === quickPlan.date,
                  onSelect: () => actions.plan(task, quickPlan.date),
                },
                {
                  label: "Tag planen …",
                  icon: <IconToday size={14} />,
                  shortcut: "task.plan" as const,
                  onSelect: () => shell.openPicker("plan", task),
                },
                {
                  label: "Fällig …",
                  icon: <IconCalendar size={14} />,
                  onSelect: () => shell.openPicker("due", task),
                },
              ]
            : [
                {
                  label: "Wieder öffnen",
                  icon: <IconPlay size={14} />,
                  onSelect: () =>
                    actions.setStatus(task, "todo", "Wieder geöffnet"),
                },
              ]),
          ...(backlog && !task.dueOn
            ? [
                {
                  label: "7 Tage behalten",
                  icon: <IconCalendar size={14} />,
                  shortcut: "task.extend" as const,
                  onSelect: () => void actions.extend(task),
                },
              ]
            : []),
          ...(!backlog && !closed
            ? [
                {
                  label: "In den Backlog",
                  icon: <IconBacklog size={14} />,
                  shortcut: "task.backlog" as const,
                  onSelect: () => actions.toBacklog(task),
                },
              ]
            : []),
          "separator",
          {
            label: "Zuweisen …",
            icon: <IconUser size={14} />,
            shortcut: "task.assign",
            onSelect: () => shell.openPicker("assignee", task),
          },
          ...(canTime
            ? [
                {
                  label: myTimer ? "Timer stoppen" : "Timer starten",
                  icon: myTimer ? (
                    <IconPause size={14} />
                  ) : (
                    <IconClock size={14} />
                  ),
                  onSelect: () => {
                    if (myTimer) timer?.stop();
                    else
                      void timer
                        ?.start({ task: task.num, label: task.title })
                        .catch((error) => toast.error(errorText(error)));
                  },
                },
              ]
            : []),
          ...(!closed
            ? [
                task.blocker
                  ? {
                      label: "Blocker aufheben",
                      icon: <IconCheck size={14} />,
                      onSelect: () => actions.unblock(task),
                    }
                  : {
                      label: "Blocker setzen …",
                      icon: <IconBlock size={14} />,
                      onSelect: () => {
                        onOpen(task);
                        requestBlocker(task.num);
                      },
                    },
              ]
            : []),
          "separator",
          {
            label: backlog ? "Weg damit" : "In den Papierkorb",
            icon: <IconTrash size={14} />,
            shortcut: backlog ? "task.drop" : undefined,
            tone: "danger",
            onSelect: () =>
              actions.setStatus(
                task,
                "trash",
                backlog ? "Weg damit" : "In den Papierkorb",
              ),
          },
        ];

  return (
    <Menu
      label="Aktionen"
      trigger={
        <Button
          variant="ghost"
          size="sm"
          square
          aria-label={`Aktionen für ${task.title}`}
          className="max-sm:size-11 pointer-coarse:size-11"
          icon={<IconMore size={16} />}
        />
      }
      items={extra ? [extra, "separator", ...items] : items}
    />
  );
}
