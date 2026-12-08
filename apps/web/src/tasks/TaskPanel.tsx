import { Link, useSearch } from "@tanstack/react-router";
import {
  type CSSProperties,
  type ReactNode,
  useEffect,
  useRef,
  useState,
} from "react";
import { TaskDispatch } from "../agents/Workers";
import { RequestLog } from "../inbox/RequestCards";
import { useShortcut } from "../keyboard/registry";
import { ApiError, errorText } from "../lib/api";
import { useAreaOn } from "../shell/areas";
import { useActors, useMe, useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { TaskTime } from "../time/TaskTime";
import { useTimer } from "../time/Timer";
import { ActorName, Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { FieldChip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { Sheet, SheetClose } from "../ui/Dialog";
import { FieldMessage, Input } from "../ui/Input";
import {
  IconBacklog,
  IconBlock,
  IconCalendar,
  IconCheck,
  IconChevron,
  IconClock,
  IconClose,
  IconFlag,
  IconFolder,
  IconLink,
  IconMore,
  IconPause,
  IconPin,
  IconPlay,
  IconPlus,
  IconToday,
  IconTrash,
  IconUndo,
  IconUser,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { Menu, type MenuEntry, Popover } from "../ui/Menu";
import { MetalFill } from "../ui/Metal";
import { MultipleChoice } from "../ui/MultipleChoice";
import { ringState, StateRing } from "../ui/StateRing";
import { toast } from "../ui/Toast";
import { RunAcknowledgement, TaskRunHistory } from "./AgentRuns";
import { useTaskActions } from "./actions";
import { DictateButton } from "./Dictate";
import {
  daysLeft,
  dueLabel,
  expiryPhrase,
  priorityLabel,
  sideLabel,
  statusShortLabel,
  type TaskDetail,
  taskId,
  weightLabel,
} from "./model";
import {
  CommentComposer,
  Comments,
  composerId,
  Suggestions,
} from "./panel/Comments";
import { InlineText } from "./panel/Editors";
import { History } from "./panel/History";
import { Links } from "./panel/Links";
import { hasStand, TaskStand } from "./panel/Stand";
import { TaskTags } from "./panel/Tags";
import {
  type FieldKind,
  fieldLabel,
  PickerCommand,
  useApplyField,
} from "./pickers";
import { useTask } from "./queries";
import { VoiceMemo } from "./VoiceMemo";

const TOUCH_CHIP =
  "max-sm:h-11! max-sm:pr-4 max-sm:pl-3 max-sm:text-body pointer-coarse:h-11!";
const MIN_RESTORE_REASON = 3;

/** The task panel. Opens on any page when the URL has `?t=<num>`. */
export function TaskPanel() {
  const search: { t?: number } = useSearch({ strict: false });
  const openTask = useOpenTask();
  const [shown, setShown] = useState(search.t);
  if (search.t !== undefined && search.t !== shown) setShown(search.t);
  return (
    <Sheet
      open={search.t !== undefined}
      onOpenChange={(open) => !open && openTask(undefined)}
      title={shown ? `Aufgabe ${taskId(shown)}` : "Aufgabe"}
      onClosed={() => setShown(undefined)}
    >
      {shown !== undefined && <PanelBody key={shown} num={shown} />}
    </Sheet>
  );
}

function PanelBody({ num }: { num: number }) {
  const { data: task, error } = useTask(num);
  if (!task)
    return (
      <>
        <PanelHeader num={num} />
        {error && (
          <p className="px-5 py-10 text-center text-body text-text-2">
            {error instanceof ApiError && error.code === "not_found"
              ? `${taskId(num)} gibt es nicht.`
              : errorText(error)}
          </p>
        )}
      </>
    );
  return <PanelContent task={task} />;
}

function PanelHeader({
  num,
  children,
  actions,
}: {
  num: number;
  children?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="relative flex min-h-[60px] shrink-0 items-center gap-2 pr-4 pl-4 max-sm:min-h-14 max-sm:pr-3 max-sm:pl-3.5">
      {children ?? (
        <span className="shrink-0 pl-1 font-mono whitespace-nowrap text-meta text-text-2">
          {taskId(num)}
        </span>
      )}
      <div className="ml-auto flex shrink-0 items-center gap-0.5">
        {actions}
        <SheetClose
          render={
            <Button
              variant="ghost"
              square
              aria-label="Schließen"
              title="Schließen (Esc)"
              className="-mr-1 max-sm:size-11 pointer-coarse:size-11"
              icon={<IconClose />}
            />
          }
        />
      </div>
    </div>
  );
}

function Banner({
  tone,
  children,
}: {
  tone: "draft" | "gold" | "warn";
  children: ReactNode;
}) {
  return (
    <div
      className={cx(
        "flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[16px] py-3 pr-3 pl-4 text-body",
        tone === "draft" && "border border-dashed border-white/35 text-text-2",
        tone === "gold" &&
          "bg-[linear-gradient(180deg,rgb(255_111_74/0.14),rgb(255_111_74/0.05))] text-text shadow-[inset_0_0_0_1px_rgb(255_111_74/0.4)]",
        tone === "warn" &&
          "items-start bg-[linear-gradient(180deg,rgb(255_196_90/0.13),rgb(255_196_90/0.04))] text-text shadow-[inset_0_0_0_1px_rgb(255_196_90/0.38)]",
      )}
    >
      {children}
    </div>
  );
}

/** A task whose panel should open on the blocker form (from the palette). */
let blockerRequest: number | null = null;
const blockerListeners = new Set<() => void>();
export function requestBlocker(num: number) {
  blockerRequest = num;
  for (const listener of blockerListeners) listener();
}

function PanelContent({ task }: { task: TaskDetail }) {
  const me = useMe();
  const actors = useActors();
  const projects = useProjects();
  const timer = useTimer();
  const actions = useTaskActions();
  const apply = useApplyField();
  const [field, setField] = useState<FieldKind | null>(null);
  const [addOpen, setAddOpen] = useState(false);
  const [addingTag, setAddingTag] = useState(false);
  const [addingLink, setAddingLink] = useState(false);
  const [blocking, setBlocking] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [editingOptions, setEditingOptions] = useState(false);
  const [answeringFreely, setAnsweringFreely] = useState(false);
  useEffect(() => {
    const check = () => {
      if (blockerRequest !== task.num) return;
      blockerRequest = null;
      setBlocking(true);
    };
    check();
    blockerListeners.add(check);
    return () => {
      blockerListeners.delete(check);
    };
  }, [task.num]);

  const creator = actors.byHandle.get(task.creator);
  const assignee = task.assignee
    ? actors.byHandle.get(task.assignee)
    : undefined;
  const project = task.project ? projects.bySlug.get(task.project) : undefined;
  const draft = task.status === "draft";
  const review = task.status === "review";
  const trash = task.status === "trash";
  const done = task.status === "done";
  const closed = done || trash;
  const canApprove = review && (task.weight !== "big" || me.role === "owner");
  const approver = actors.humans.find((actor) => actor.role === "owner");
  const canAnswer = !task.assignee || task.assignee === me.handle;
  const myTimer = timer?.entry?.task?.num === task.num;
  const running = myTimer || task.time.running.length > 0;
  const tracked = task.time.seconds > 0;
  const canTime = !!timer && (myTimer || (!!task.project && !draft && !closed));
  const showProject = !!project;
  const showSide = project?.tier === "produkt" && !!task.side;
  const showPlan = !draft && !closed && !!task.plannedOn;
  const showDue = !!task.dueOn;
  const showPriority = task.priority !== "mid";
  const showWeight = task.weight !== "easy";
  const chipVisible: Record<FieldKind, boolean> = {
    assignee: true,
    project: showProject,
    side: showSide,
    plan: showPlan,
    due: showDue,
    priority: showPriority,
    weight: showWeight,
  };
  const addPickerField = field && !chipVisible[field] ? field : null;
  const addPopoverOpen = addOpen || addPickerField !== null;
  const hasHiddenFields =
    (!draft && !closed && !showPlan) ||
    !showDue ||
    !showProject ||
    (project?.tier === "produkt" && !showSide) ||
    !showPriority ||
    !showWeight;
  const expiring =
    task.status === "backlog" && task.expiresAt && !task.dueOn
      ? daysLeft(task.expiresAt)
      : null;

  const on = { scope: "panel" as const };
  useShortcut(
    "task.done",
    () =>
      draft
        ? actions.reject(task)
        : closed
          ? undefined
          : actions.complete(task),
    on,
  );
  useShortcut(
    "task.start",
    () => !draft && !closed && actions.toggleStart(task),
    on,
  );
  useShortcut(
    "task.backlog",
    () => !draft && !trash && actions.toBacklog(task),
    on,
  );
  useShortcut(
    "task.assign",
    () => (draft ? actions.approve(task) : setField("assignee")),
    on,
  );
  useShortcut("task.priority", () => setField("priority"), on);
  useShortcut("task.project", () => setField("project"), on);
  useShortcut("task.plan", () => !draft && !closed && setField("plan"), on);

  const chip = (
    kind: FieldKind,
    value: ReactNode,
    icon: ReactNode,
    className?: string,
  ) => (
    <Popover
      key={kind}
      open={field === kind}
      onOpenChange={(open) => {
        if (open) setAddOpen(false);
        setField(open ? kind : null);
      }}
      className="w-72 overflow-hidden"
      trigger={
        <FieldChip
          label={fieldLabel[kind]}
          value={value}
          icon={icon}
          className={cx(TOUCH_CHIP, className)}
        />
      }
    >
      <PickerCommand
        kind={kind}
        values={task}
        onSelect={(value) => {
          apply(kind, task, value);
          setField(null);
        }}
      />
    </Popover>
  );

  const statusItems: MenuEntry[] = draft
    ? [
        {
          label: "Freigeben (Offen)",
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
    : trash
      ? [
          {
            label: "Aus Papierkorb holen …",
            icon: <IconUndo size={14} />,
            onSelect: () => setRestoring(true),
          },
        ]
      : [
          ...(task.status === "doing"
            ? [
                {
                  label: "Pausieren (Offen)",
                  icon: <IconPause size={14} />,
                  shortcut: "task.start" as const,
                  onSelect: () => actions.setStatus(task, "todo", "Pausiert"),
                },
              ]
            : [
                {
                  label: "In Arbeit (Starten)",
                  icon: <IconPlay size={14} />,
                  shortcut: "task.start" as const,
                  onSelect: () => actions.setStatus(task, "doing", "Gestartet"),
                },
                {
                  label: "Offen",
                  icon: <StateRing state="open" size={14} />,
                  disabled: task.status === "todo",
                  onSelect: () =>
                    actions.setStatus(
                      task,
                      "todo",
                      done ? "Wieder geöffnet" : "Auf Offen gesetzt",
                    ),
                },
              ]),
          ...(task.blocker
            ? [
                {
                  label: "Blocker aufheben",
                  icon: <IconCheck size={14} />,
                  onSelect: () => actions.unblock(task),
                },
                {
                  label: "Blocker ändern …",
                  icon: <IconBlock size={14} />,
                  onSelect: () => setBlocking(true),
                },
              ]
            : [
                {
                  label: "Blockiert …",
                  icon: <IconBlock size={14} />,
                  onSelect: () => setBlocking(true),
                },
              ]),
          {
            label: "Backlog",
            icon: <IconBacklog size={14} />,
            shortcut: "task.backlog",
            disabled: task.status === "backlog",
            onSelect: () => actions.toBacklog(task),
          },
          "separator",
          {
            label: review && canApprove ? "Freigeben & erledigen" : "Erledigt",
            icon: <StateRing state="done" size={14} />,
            shortcut: "task.done",
            disabled: done || (review && !canApprove),
            onSelect: () => actions.complete(task),
          },
          {
            label: "In den Papierkorb",
            icon: <IconTrash size={14} />,
            tone: "danger",
            onSelect: () => actions.toTrash(task),
          },
        ];

  const moreItems: MenuEntry[] = [
    ...(!draft && !closed
      ? [
          {
            label: "Für Tag einplanen …",
            icon: <IconToday size={14} />,
            shortcut: "task.plan" as const,
            onSelect: () => setField("plan"),
          },
          {
            label: "Fälligkeit ändern …",
            icon: <IconCalendar size={14} />,
            onSelect: () => setField("due"),
          },
        ]
      : []),
    ...(canTime
      ? [
          {
            label: myTimer ? "Timer stoppen" : "Timer starten",
            icon: myTimer ? <IconPause size={14} /> : <IconClock size={14} />,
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
    ...(timer && !draft && !trash
      ? [
          {
            label: "Zeit nachtragen",
            icon: <IconClock size={14} />,
            onSelect: () => timer.openLine(`Z-${task.num} `),
          },
        ]
      : []),
    ...(["todo", "backlog", "doing"].includes(task.status) &&
    task.assignee === me.handle
      ? [
          {
            label: "Zurück an die Pinnwand",
            icon: <IconPin size={14} />,
            onSelect: () => actions.release(task),
          },
        ]
      : []),
    "separator",
    {
      label: task.options?.length
        ? "Antwortoptionen ändern"
        : "Antwortoptionen",
      icon: <span className="font-mono text-[11px]">1·2</span>,
      onSelect: () => setEditingOptions(true),
    },
    "separator",
    {
      label: "In den Papierkorb",
      icon: <IconTrash size={14} />,
      tone: "danger",
      disabled: trash || draft,
      onSelect: () => actions.toTrash(task),
    },
  ];

  const startable = ["todo", "backlog", "doing"].includes(task.status);
  const statusText =
    task.blocker && !closed ? "Blockiert" : statusShortLabel[task.status];

  return (
    <>
      {/* The project's light falls in from the top corner. */}
      <span
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 top-0 h-72 bg-[radial-gradient(80%_100%_at_85%_-20%,color-mix(in_oklab,var(--h)_30%,transparent),transparent_72%)]"
        style={
          {
            "--h": project ? projects.hue(project.slug) : "#6f9dff",
          } as CSSProperties
        }
      />
      <PanelHeader
        num={task.num}
        actions={
          <Menu
            label="Weitere Aktionen"
            trigger={
              <Button
                variant="ghost"
                square
                aria-label="Weitere Aktionen"
                className="max-sm:size-11 pointer-coarse:size-11"
                icon={<IconMore />}
              />
            }
            items={moreItems}
          />
        }
      >
        <div className="flex min-w-0 items-center gap-1.5">
          {/* Dedicated, unmistakable done ring — separate from the status dropdown. */}
          {!draft && !trash && (
            <button
              type="button"
              disabled={review && !canApprove}
              aria-label={
                done
                  ? "Wieder öffnen"
                  : review
                    ? canApprove
                      ? "Freigeben und erledigen"
                      : "Wartet auf Freigabe"
                    : "Als erledigt markieren"
              }
              title={
                done
                  ? "Wieder öffnen"
                  : review && !canApprove
                    ? "Große Aufgaben kann nur der Inhaber freigeben"
                    : "Als erledigt markieren (X)"
              }
              onClick={() =>
                done
                  ? actions.setStatus(task, "todo", "Wieder geöffnet")
                  : actions.complete(task)
              }
              className="press -ml-1 grid size-9 shrink-0 place-items-center rounded-full outline-none transition-colors duration-150 focus-visible:outline-solid disabled:opacity-45 hover-fine:enabled:bg-fill-2 max-sm:size-11 pointer-coarse:size-11"
            >
              <StateRing state={done ? "done" : ringState(task)} size={20} />
            </button>
          )}
          {/* Real status control with all states one step away. */}
          <Menu
            align="start"
            label="Status ändern"
            trigger={
              <button
                type="button"
                aria-label={`Status: ${statusText}`}
                className={cx(
                  "press flex h-8 shrink-0 items-center gap-1.5 rounded-full bg-fill-2 pr-2.5 pl-3 text-meta font-semibold shadow-[inset_0_0_0_1px_var(--color-line),inset_0_1px_0_rgb(255_255_255/0.12)] outline-none transition-[background-color,transform] duration-150 ease-out focus-visible:outline-solid hover-fine:bg-fill-3 max-sm:h-11 max-sm:pr-3 max-sm:pl-3 pointer-coarse:h-11",
                  task.blocker && !closed && "text-bernstein",
                  review && !task.blocker && "text-[#ffd9cd]",
                )}
              >
                <span className="whitespace-nowrap">{statusText}</span>
                <IconChevron
                  size={12}
                  className="shrink-0 rotate-90 opacity-65"
                />
              </button>
            }
            items={statusItems}
          />
          {/* Starting is the most frequent change: one click, next to the status. */}
          {startable && (
            <Button
              size="sm"
              variant="ghost"
              title={task.status === "doing" ? "Pausieren (S)" : "Starten (S)"}
              icon={
                task.status === "doing" ? (
                  <IconPause size={14} />
                ) : (
                  <IconPlay size={14} />
                )
              }
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => actions.toggleStart(task)}
            >
              {task.status === "doing" ? "Pausieren" : "Starten"}
            </Button>
          )}
          <span className="shrink-0 pl-1 font-mono whitespace-nowrap text-meta text-text-3 max-sm:hidden">
            {taskId(task.num)}
          </span>
        </div>
      </PanelHeader>

      <div className="relative flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto overscroll-contain px-6 pt-1 pb-8 max-sm:px-5">
        <div
          className={cx(
            "flex items-center gap-2",
            !task.routine && "sm:hidden",
          )}
        >
          <span className="hidden font-mono text-[12px] text-text-3 max-sm:inline">
            {taskId(task.num)}
          </span>
          {task.routine && (
            <Link
              to="/"
              search={{ routinen: true, t: undefined }}
              className="truncate text-meta text-text-2 underline decoration-line-strong underline-offset-4"
            >
              Aus Routine {task.routine.title}
            </Link>
          )}
        </div>

        <div className="flex flex-col gap-1.5">
          <InlineText
            label="Titel"
            value={task.title}
            placeholder="Titel"
            onSave={(title) =>
              actions.update(task, { title }, { inline: true })
            }
            className="text-panel font-semibold tracking-[-0.018em] text-balance"
          />
          <InlineText
            label="Beschreibung"
            multiline
            value={task.body ?? ""}
            placeholder="Ein, zwei Sätze dazu"
            onSave={(body) =>
              actions.update(task, { body: body || null }, { inline: true })
            }
            className="text-body text-text-2 focus:text-text"
          />
        </div>
        {editingOptions ? (
          <OptionsForm
            initial={task.options ?? []}
            initialMultiple={task.multiple}
            onCancel={() => setEditingOptions(false)}
            onSave={async (options, multiple) => {
              // Unchanged choices are not a new question; an answer given
              // meanwhile stays.
              if (
                JSON.stringify(options) !== JSON.stringify(task.options) ||
                multiple !== task.multiple
              )
                await actions.update(
                  task,
                  { options, multiple },
                  { undoLabel: "Antwortoptionen geändert", inline: true },
                );
              setEditingOptions(false);
            }}
          />
        ) : task.options?.length ? (
          <Choice
            task={task}
            canAnswer={canAnswer && !closed}
            onOther={() => {
              setAnsweringFreely(true);
              document.getElementById(composerId)?.focus();
            }}
          />
        ) : null}
        {hasStand(task) && <TaskStand task={task} />}
        {task.voiceFileId && task.sourceId && (
          <VoiceMemo
            fileId={task.voiceFileId}
            sourceId={task.sourceId}
            num={task.num}
          />
        )}

        {/* What needs a decision or what an agent proposed/did comes right under the title. */}
        {draft && (
          <Banner tone="draft">
            <span className="flex-1">
              Entwurf
              {creator && (
                <>
                  {" "}
                  von <ActorName actor={creator} className="text-text" />
                </>
              )}
              <span className="block text-meta text-text-2">
                Zählt erst, wenn ein Mensch freigibt.
              </span>
            </span>
            <Button
              size="sm"
              variant="primary"
              shortcut="task.assign"
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => actions.approve(task)}
            >
              Freigeben
            </Button>
            <Button
              size="sm"
              variant="ghost"
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => actions.reject(task)}
            >
              Verwerfen <Kbd shortcut="task.done" />
            </Button>
          </Banner>
        )}
        {review && (
          <Banner tone="gold">
            <span className="flex-1 font-semibold text-[#ffd9cd]">
              Wartet auf Freigabe
              {!canApprove && approver && (
                <span className="block text-meta font-normal text-text-2">
                  Große Aufgaben kann nur {approver.name} freigeben.
                </span>
              )}
            </span>
            {canApprove && (
              <>
                <Button
                  size="sm"
                  variant="primary"
                  className="max-sm:h-11 pointer-coarse:h-11"
                  onClick={() => actions.approve(task)}
                >
                  Freigeben
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  className="max-sm:h-11 pointer-coarse:h-11"
                  onClick={() => actions.reject(task)}
                >
                  Zurückgeben
                </Button>
              </>
            )}
          </Banner>
        )}
        {trash && (
          <RestoreBanner
            open={restoring}
            onOpen={() => setRestoring(true)}
            onCancel={() => setRestoring(false)}
            onRestore={async (reason, status) => {
              await actions.restore(task, reason, status);
              setRestoring(false);
            }}
          />
        )}
        {expiring !== null && (
          <Banner tone={expiring <= 1 ? "gold" : "warn"}>
            <span className="min-w-0 flex-1 text-meta">
              <b className="font-semibold">{expiryPhrase(expiring)}</b>
            </span>
            <Button
              size="sm"
              variant="secondary"
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => void actions.extend(task)}
            >
              7 Tage behalten
            </Button>
          </Banner>
        )}

        <Suggestions task={task} />
        <TaskDispatch task={task} />
        <RunAcknowledgement task={task.num} uncertain={task.uncertainRunId} />
        <TaskRunHistory task={task.num} />
        <RequestLog task={task.num} />

        {task.blocker && !blocking && (
          <Banner tone="warn">
            <IconBlock size={17} className="mt-[3px] shrink-0 text-bernstein" />
            <span className="min-w-0 flex-1 break-words">
              <b className="block text-[14px] font-semibold text-bernstein">
                Blockiert
              </b>
              {task.blocker}
            </span>
            <Button
              size="sm"
              variant="secondary"
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => actions.unblock(task)}
            >
              Gelöst
            </Button>
          </Banner>
        )}
        {blocking && (
          <BlockerForm
            initial={task.blocker ?? ""}
            onCancel={() => setBlocking(false)}
            onSave={async (text) => {
              await actions.block(task, text);
              setBlocking(false);
            }}
          />
        )}

        {/* One calm metadata bar: only what is set, plus a single "+" for everything else. */}
        <div className="flex flex-col gap-2">
          <div className="flex flex-wrap items-center gap-1.5">
            <Popover
              open={field === "assignee"}
              onOpenChange={(open) => {
                if (open) setAddOpen(false);
                setField(open ? "assignee" : null);
              }}
              className="w-72 overflow-hidden"
              trigger={
                <button
                  type="button"
                  aria-label={
                    assignee
                      ? `${fieldLabel.assignee}: ${assignee.kind === "agent" ? assignee.handle : assignee.name}`
                      : fieldLabel.assignee
                  }
                  className="press inline-flex h-[30px] max-w-full shrink-0 items-center gap-1.5 rounded-full bg-fill-1 pr-3 pl-1.5 text-meta font-medium text-text shadow-[inset_0_0_0_1px_var(--color-line),inset_0_1px_0_rgb(255_255_255/0.08)] outline-none transition-[background-color,box-shadow,transform] duration-150 ease-out hover-fine:bg-fill-3 focus-visible:outline-solid data-[popup-open]:bg-strom/20 data-[popup-open]:shadow-[inset_0_0_0_1px_rgb(111_157_255/0.6)] max-sm:h-11 max-sm:pr-4 max-sm:pl-2 max-sm:text-body pointer-coarse:h-11"
                >
                  {assignee ? (
                    <Avatar
                      actor={assignee}
                      size="xs"
                      me={assignee.handle === me.handle}
                    />
                  ) : (
                    <span className="grid size-5 shrink-0 place-items-center rounded-full border border-dashed border-white/35 text-text-2">
                      <IconUser size={12} />
                    </span>
                  )}
                  <span className="truncate">
                    {assignee ? <ActorName actor={assignee} /> : "Noch niemand"}
                  </span>
                </button>
              }
            >
              <PickerCommand
                kind="assignee"
                values={task}
                onSelect={(value) => {
                  apply("assignee", task, value);
                  setField(null);
                }}
              />
            </Popover>
            {showProject &&
              chip(
                "project",
                project.name,
                <Bead hue={projects.hue(project.slug)} />,
              )}
            {showSide &&
              chip(
                "side",
                task.side && sideLabel[task.side],
                task.side ? (
                  <MetalFill
                    kind={task.side === "sales" ? "rose" : "gunmetal"}
                    className="block size-2 rounded-full"
                  />
                ) : null,
              )}
            {showPlan &&
              chip(
                "plan",
                task.plannedOn ? `Geplant · ${dueLabel(task.plannedOn)}` : null,
                <IconToday size={14} />,
                "bg-strom/14 text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.35)]",
              )}
            {showDue &&
              chip(
                "due",
                task.dueOn ? `Fällig · ${dueLabel(task.dueOn)}` : null,
                <IconCalendar size={14} />,
              )}
            {showPriority &&
              chip(
                "priority",
                priorityLabel[task.priority],
                <IconFlag size={14} />,
                task.priority === "high"
                  ? "bg-glut/15 text-[#ffd9cd] shadow-[inset_0_0_0_1px_rgb(255_111_74/0.45)] [&>span:first-child]:text-glut"
                  : undefined,
              )}
            {showWeight && chip("weight", weightLabel[task.weight], null)}
            <EnabledTaskTime task={task} />
            <TaskTags
              task={task}
              readOnly={draft}
              adding={addingTag}
              onAddingChange={setAddingTag}
              hideAddButton
            />
            <Popover
              open={addPopoverOpen}
              onOpenChange={(open) => {
                if (open) {
                  setAddOpen(true);
                } else {
                  setAddOpen(false);
                  if (addPickerField) setField(null);
                }
              }}
              align="start"
              className={cx(
                "overflow-hidden",
                addPickerField ? "w-72" : "w-60 p-1.5",
              )}
              trigger={
                <button
                  type="button"
                  aria-label="Hinzufügen"
                  title="Feld, Tag oder Verknüpfung hinzufügen"
                  className="press inline-flex size-[30px] shrink-0 items-center justify-center rounded-full bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] outline-none transition-[background-color,color,transform] duration-150 ease-out hover-fine:bg-fill-3 hover-fine:text-text focus-visible:outline-solid data-[popup-open]:bg-strom/20 data-[popup-open]:text-text data-[popup-open]:shadow-[inset_0_0_0_1px_rgb(111_157_255/0.6)] max-sm:size-11 pointer-coarse:size-11"
                >
                  <IconPlus size={14} />
                </button>
              }
            >
              {addPickerField ? (
                <PickerCommand
                  kind={addPickerField}
                  values={task}
                  onSelect={(value) => {
                    apply(addPickerField, task, value);
                    setField(null);
                    setAddOpen(false);
                  }}
                />
              ) : (
                <div className="flex flex-col gap-0.5 text-meta">
                  {!draft && !closed && !showPlan && (
                    <AddMenuItem
                      icon={<IconToday size={14} />}
                      label="Für Tag einplanen …"
                      shortcut="task.plan"
                      onClick={() => setField("plan")}
                    />
                  )}
                  {!showDue && (
                    <AddMenuItem
                      icon={<IconCalendar size={14} />}
                      label="Fälligkeit …"
                      onClick={() => setField("due")}
                    />
                  )}
                  {!showProject && (
                    <AddMenuItem
                      icon={<IconFolder size={14} />}
                      label="Projekt …"
                      shortcut="task.project"
                      onClick={() => setField("project")}
                    />
                  )}
                  {project?.tier === "produkt" && !showSide && (
                    <AddMenuItem
                      icon={<IconFolder size={14} />}
                      label="Seite …"
                      onClick={() => setField("side")}
                    />
                  )}
                  {!showPriority && (
                    <AddMenuItem
                      icon={<IconFlag size={14} />}
                      label="Priorität …"
                      shortcut="task.priority"
                      onClick={() => setField("priority")}
                    />
                  )}
                  {!showWeight && (
                    <AddMenuItem
                      icon={<span className="font-mono text-[11px]">G</span>}
                      label="Gewicht …"
                      onClick={() => setField("weight")}
                    />
                  )}
                  {hasHiddenFields && <div className="my-1 h-px bg-line" />}
                  {!draft && (
                    <AddMenuItem
                      icon={<IconPlus size={14} />}
                      label="Tag hinzufügen"
                      onClick={() => {
                        setAddOpen(false);
                        setAddingTag(true);
                      }}
                    />
                  )}
                  <AddMenuItem
                    icon={<IconLink size={14} />}
                    label="Aufgabe verknüpfen"
                    onClick={() => {
                      setAddOpen(false);
                      setAddingLink(true);
                    }}
                  />
                  {!tracked &&
                    !running &&
                    (canTime || (timer && !draft && !trash)) && (
                      <>
                        <div className="my-1 h-px bg-line" />
                        {canTime && (
                          <AddMenuItem
                            icon={<IconClock size={14} />}
                            label="Timer starten"
                            onClick={() => {
                              setAddOpen(false);
                              void timer
                                ?.start({ task: task.num, label: task.title })
                                .catch((error) =>
                                  toast.error(errorText(error)),
                                );
                            }}
                          />
                        )}
                        {timer && !draft && !trash && (
                          <AddMenuItem
                            icon={<IconClock size={14} />}
                            label="Zeit nachtragen"
                            onClick={() => {
                              setAddOpen(false);
                              timer.openLine(`Z-${task.num} `);
                            }}
                          />
                        )}
                      </>
                    )}
                </div>
              )}
            </Popover>
          </div>
          {creator && creator.handle !== assignee?.handle && (
            <p className="text-[12.5px] text-text-3">
              von <ActorName actor={creator} className="text-text-2" />
            </p>
          )}
        </div>

        {/* Conversation immediately follows metadata; empty states stay hidden. */}
        <Comments task={task} />
        <Links
          task={task}
          adding={addingLink}
          onAddingChange={setAddingLink}
          hideEmptyButton
        />
        {!hasStand(task) && !draft && !trash && <TaskStand task={task} />}
        <History num={task.num} />
      </div>
      <CommentComposer
        num={task.num}
        placeholder={
          answeringFreely ? "Deine Antwort, in eigenen Worten" : undefined
        }
      />
    </>
  );
}

function AddMenuItem({
  icon,
  label,
  shortcut,
  onClick,
}: {
  icon: ReactNode;
  label: string;
  shortcut?: "task.plan" | "task.project" | "task.priority";
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="press flex min-h-9 w-full items-center gap-2.5 rounded-[10px] px-2.5 text-left text-text outline-none transition-colors duration-150 hover-fine:bg-fill-2 focus-visible:bg-fill-2 max-sm:min-h-11 pointer-coarse:min-h-11"
    >
      <span className="grid size-4 shrink-0 place-items-center text-text-2">
        {icon}
      </span>
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {shortcut && <Kbd shortcut={shortcut} />}
    </button>
  );
}

function RestoreBanner({
  open,
  onOpen,
  onCancel,
  onRestore,
}: {
  open: boolean;
  onOpen: () => void;
  onCancel: () => void;
  onRestore: (reason: string, status: "todo" | "backlog") => Promise<void>;
}) {
  const [reason, setReason] = useState("");
  const reasonRef = useRef<HTMLInputElement>(null);
  const [error, setError] = useState<string | null>(null);
  const ready = reason.trim().length >= MIN_RESTORE_REASON;

  const submit = async (status: "todo" | "backlog") => {
    if (!ready) return;
    try {
      await onRestore(reason.trim(), status);
    } catch (failure) {
      setError(errorText(failure));
    }
  };

  if (!open)
    return (
      <Banner tone="draft">
        <span className="flex-1">
          Im Papierkorb
          <span className="block text-meta text-text-3">
            Zum Zurückholen kurz sagen, warum sie wieder gebraucht wird.
          </span>
        </span>
        <Button
          size="sm"
          variant="secondary"
          icon={<IconUndo size={14} />}
          className="max-sm:h-11 pointer-coarse:h-11"
          onClick={onOpen}
        >
          Zurückholen
        </Button>
      </Banner>
    );

  return (
    <form
      className="flex flex-col gap-2 rounded-[16px] border border-line-strong bg-fill-1 p-3.5"
      onSubmit={(event) => {
        event.preventDefault();
        void submit("backlog");
      }}
    >
      <span className="relative">
        <Input
          autoFocus
          ref={reasonRef}
          aria-label="Warum soll die Aufgabe zurück?"
          className="pr-12 max-sm:pr-14"
          placeholder="Warum soll sie zurück?"
          value={reason}
          maxLength={1500}
          aria-invalid={!!error}
          onChange={(event) => {
            setReason(event.target.value);
            setError(null);
          }}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              onCancel();
            }
          }}
        />
        <span className="absolute top-1/2 right-1 -translate-y-1/2">
          <DictateButton
            field={reasonRef}
            onText={(next) => {
              setReason(next);
              setError(null);
            }}
          />
        </span>
      </span>
      <FieldMessage>{error}</FieldMessage>
      <div className="flex flex-wrap gap-2">
        <Button
          type="submit"
          size="sm"
          variant="secondary"
          disabled={!ready}
          className="max-sm:h-11 pointer-coarse:h-11"
        >
          In den Backlog
        </Button>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          disabled={!ready}
          className="max-sm:h-11 pointer-coarse:h-11"
          onClick={() => void submit("todo")}
        >
          In Heute
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="max-sm:h-11 pointer-coarse:h-11"
          onClick={onCancel}
        >
          Abbrechen
        </Button>
      </div>
    </form>
  );
}

function BlockerForm({
  initial,
  onSave,
  onCancel,
}: {
  initial: string;
  onSave: (text: string) => Promise<void>;
  onCancel: () => void;
}) {
  const [text, setText] = useState(initial);
  const textRef = useRef<HTMLInputElement>(null);
  const [error, setError] = useState<string | null>(null);
  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={async (event) => {
        event.preventDefault();
        if (!text.trim()) return;
        try {
          await onSave(text.trim());
        } catch (failure) {
          setError(errorText(failure));
        }
      }}
    >
      <span className="relative">
        <Input
          autoFocus
          ref={textRef}
          aria-label="Was blockiert?"
          className="pr-12 max-sm:pr-14"
          placeholder="Was blockiert?"
          value={text}
          aria-invalid={!!error}
          onChange={(event) => {
            setText(event.target.value);
            setError(null);
          }}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              onCancel();
            }
          }}
        />
        <span className="absolute top-1/2 right-1 -translate-y-1/2">
          <DictateButton
            field={textRef}
            onText={(next) => {
              setText(next);
              setError(null);
            }}
          />
        </span>
      </span>
      <FieldMessage>{error}</FieldMessage>
      <div className="flex gap-2">
        <Button
          type="submit"
          size="sm"
          variant="secondary"
          disabled={!text.trim()}
          className="max-sm:h-11 pointer-coarse:h-11"
        >
          Blocker setzen
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="max-sm:h-11 pointer-coarse:h-11"
          onClick={onCancel}
        >
          Abbrechen
        </Button>
      </div>
    </form>
  );
}

function OptionsForm({
  initial,
  initialMultiple,
  onSave,
  onCancel,
}: {
  initial: string[];
  initialMultiple: boolean;
  onSave: (options: string[] | null, multiple: boolean) => Promise<void>;
  onCancel: () => void;
}) {
  const [multiple, setMultiple] = useState(initialMultiple);
  const [options, setOptions] = useState(() =>
    [...initial, "", "", "", ""].slice(
      0,
      Math.max(2, Math.min(4, initial.length + 1)),
    ),
  );
  const [error, setError] = useState<string | null>(null);
  const filled = options.map((o) => o.trim()).filter(Boolean);
  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={async (event) => {
        event.preventDefault();
        try {
          await onSave(
            filled.length ? filled : null,
            !!filled.length && multiple,
          );
        } catch (failure) {
          setError(errorText(failure));
        }
      }}
    >
      <h3 className="text-meta font-semibold text-text-2">Antwortoptionen</h3>
      <label>
        <input
          type="checkbox"
          checked={multiple}
          onChange={(event) => setMultiple(event.target.checked)}
        />{" "}
        Mehrfachauswahl
      </label>
      {options.map((option, index) => (
        <Input
          // biome-ignore lint/suspicious/noArrayIndexKey: fixed slots
          key={index}
          aria-label={`Option ${index + 1}`}
          placeholder={`Option ${index + 1}`}
          value={option}
          maxLength={120}
          onChange={(event) => {
            const next = [...options];
            next[index] = event.target.value;
            if (
              index === next.length - 1 &&
              next.length < 4 &&
              event.target.value
            )
              next.push("");
            setOptions(next);
            setError(null);
          }}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              onCancel();
            }
          }}
        />
      ))}
      <FieldMessage>
        {error ??
          (filled.length === 1
            ? "Mindestens zwei Optionen, oder keine."
            : null)}
      </FieldMessage>
      <div className="flex gap-2">
        <Button
          type="submit"
          size="sm"
          variant="secondary"
          disabled={filled.length === 1}
          className="max-sm:h-11 pointer-coarse:h-11"
        >
          Speichern
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="max-sm:h-11 pointer-coarse:h-11"
          onClick={onCancel}
        >
          Abbrechen
        </Button>
      </div>
    </form>
  );
}

/**
 * A decision someone asked for: the choices come first and are clicked, not
 * read. One click answers, says where the answer went, and closes the sheet;
 * the task goes back to an agent that asked. "Etwas anderes" opens the
 * composer (with the microphone) for an answer in one's own words.
 */
function Choice({
  task,
  canAnswer,
  onOther,
}: {
  task: TaskDetail;
  canAnswer: boolean;
  onOther: () => void;
}) {
  const actions = useTaskActions();
  const actors = useActors();
  const openTask = useOpenTask();
  const [sent, setSent] = useState<string | null>(null);
  const asker = actors.byId.get(task.askedBy ?? task.creatorId);
  const askerName = asker
    ? asker.kind === "agent"
      ? asker.handle
      : asker.name.split(" ")[0]
    : null;
  const answered = sent ?? task.answer;
  useEffect(() => {
    if (!sent) return;
    const close = setTimeout(() => openTask(undefined), 1400);
    return () => clearTimeout(close);
  }, [sent, openTask]);

  useShortcut(
    "task.answer",
    (event) => {
      const option = task.options?.[Number(event.key) - 1];
      if (option && !task.multiple && !sent) choose(option);
    },
    { scope: "panel" },
  );
  const me = useMe();
  const choose = (option: string) => {
    if (!canAnswer || option === task.answer) return;
    const first = !task.answer;
    void actions.answer(task, option).then(() => {
      if (first) setSent(option);
    });
  };
  // Several answers: tick them, confirm once; then the same as one click.
  const chooseMany = (values: string[]) => {
    if (!canAnswer) return;
    const first = !task.answer;
    void actions.answer(task, values).then(() => {
      if (first) setSent(values.join(" · "));
    });
  };

  return (
    <section aria-labelledby="choice-heading" className="flex flex-col gap-2">
      <h3 id="choice-heading" className="text-meta font-semibold text-text-2">
        {answered
          ? "Deine Antwort"
          : canAnswer
            ? askerName
              ? `${askerName} wartet auf deine Entscheidung`
              : "Deine Entscheidung"
            : "Offene Frage"}
      </h3>
      <div className="grid gap-2">
        {task.multiple && task.options ? (
          <MultipleChoice
            key={JSON.stringify([task.id, task.options, task.selections])}
            options={task.options}
            initial={task.selections}
            disabled={!canAnswer || !!sent}
            onSave={chooseMany}
          />
        ) : null}
        {task.multiple
          ? null
          : task.options?.map((option, index) => {
              const chosen = answered === option;
              return (
                <button
                  key={option}
                  type="button"
                  disabled={!canAnswer || !!sent}
                  aria-pressed={chosen}
                  onClick={() => choose(option)}
                  className={cx(
                    "press flex min-h-12 items-center gap-3 rounded-[16px] px-4 py-2.5 text-left text-body font-medium outline-none transition-[background-color,box-shadow,opacity] duration-150 focus-visible:outline-solid disabled:cursor-not-allowed",
                    chosen
                      ? "bg-strom/18 text-text shadow-[inset_0_0_0_1.5px_rgb(111_157_255/0.7)]"
                      : "bg-fill-1 text-text shadow-[inset_0_0_0_1px_var(--color-line),inset_0_1px_0_rgb(255_255_255/0.08)] hover-fine:bg-fill-3 disabled:opacity-60",
                    sent && !chosen && "opacity-40",
                  )}
                >
                  <Kbd keys={[String(index + 1)]} />
                  <span className="flex-1">{option}</span>
                  {chosen && <IconCheck size={16} className="text-strom" />}
                </button>
              );
            })}
        {canAnswer && !sent && (
          <button
            type="button"
            onClick={onOther}
            className="press flex min-h-11 items-center gap-3 rounded-[16px] px-4 text-left text-body text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid"
          >
            <span className="grid w-[18px] place-items-center">
              <IconPlus size={14} />
            </span>
            Etwas anderes …
          </button>
        )}
      </div>
      {answered && askerName && asker && asker.id !== me.id && (
        <p role="status" className="text-meta text-text-2">
          Antwort ist bei <span className="text-text">{askerName}</span>
          {asker.kind === "agent" && " · arbeitet damit weiter"}
        </p>
      )}
    </section>
  );
}

function EnabledTaskTime(props: Parameters<typeof TaskTime>[0]) {
  return useAreaOn("time") ? <TaskTime {...props} /> : null;
}
