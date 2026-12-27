import { Link } from "@tanstack/react-router";
import { fieldLimits } from "@zack/core/text-limits";
import {
  type CSSProperties,
  type ReactNode,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { TaskDispatch } from "../agents/Workers";
import { TaskFields } from "../fields/TaskFields";
import { useRights } from "../groups/rights";
import { slot, useLanguage, useT } from "../i18n";
import { RequestLog } from "../inbox/RequestCards";
import { useShortcut } from "../keyboard/registry";
import { ApiError, errorText } from "../lib/api";
import StaticText from "../markdown/StaticText";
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
import { SheetClose } from "../ui/Dialog";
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
import { onBlockerRequest, takeBlockerRequest } from "./blocker-request";
import { DictateButton } from "./Dictate";
import { useTaskKeyLookup } from "./key-index";
import {
  blockerText,
  decisionLabel,
  fieldKey,
  priorityKey,
  sideKey,
  statusShortKey,
  weightKey,
} from "./labels";
import {
  daysLeft,
  dueLabel,
  expiryPhrase,
  type NumberedTask,
  showsSides,
  type TaskDetail,
  taskId,
} from "./model";
import {
  CommentComposer,
  Comments,
  composerId,
  Suggestions,
} from "./panel/Comments";
import { InlineText, useTextFields } from "./panel/Editors";
import { finishTask, registerPanelFlush } from "./panel/finish";
import { History } from "./panel/History";
import { Links } from "./panel/Links";
import { hasStand, TaskStand } from "./panel/Stand";
import { TaskTags } from "./panel/Tags";
import { type FieldKind, PickerCommand, useApplyField } from "./pickers";
import { useTask } from "./queries";
import {
  DisplayControl,
  FullPage,
  TaskKey,
  useTaskDisplay,
} from "./TaskDisplay";
import { TaskSections } from "./TaskSections";
import { ViewTask } from "./ViewTask";
import { VoiceMemo } from "./VoiceMemo";

const TOUCH_CHIP =
  "max-sm:h-11! max-sm:pr-4 max-sm:pl-3 max-sm:text-body pointer-coarse:h-11!";

/** The panel of one task, from its number. */
export function PanelBody({ num }: { num: number }) {
  const t = useT();
  const language = useLanguage();
  const { data: task, error } = useTask(num);
  const { mayEdit } = useRights();
  if (!task || error)
    return (
      <>
        <PanelHeader task={{ num }} />
        {!error && (
          <div
            aria-hidden="true"
            className="flex flex-col gap-3 px-6 pt-1 max-sm:px-5"
          >
            <span className="h-7 w-3/4 rounded-control bg-fill-2 motion-safe:animate-pulse" />
            <span className="mt-1 flex gap-1.5">
              <span className="h-[30px] w-28 rounded-full bg-fill-1" />
              <span className="h-[30px] w-20 rounded-full bg-fill-1" />
            </span>
            <span className="h-5 rounded-control bg-fill-1" />
            <span className="h-5 w-2/3 rounded-control bg-fill-1" />
          </div>
        )}
        {error && (
          <p className="px-5 py-10 text-center text-body text-text-2">
            {error instanceof ApiError &&
            (error.code === "not_found" || error.code === "forbidden")
              ? t("webTasks.taskNotFound")
              : errorText(error, language)}
          </p>
        )}
      </>
    );
  if (!mayEdit(task.project))
    return <ViewTask task={task} header={<PanelHeader task={task} />} />;
  return <PanelContent task={task} />;
}

function PanelHeader({
  task,
  children,
  actions,
}: {
  task: NumberedTask;
  children?: ReactNode;
  actions?: ReactNode;
}) {
  const t = useT();
  const full = useContext(FullPage);
  return (
    <div className="relative flex min-h-[60px] shrink-0 items-center gap-2 pr-4 pl-4 max-sm:min-h-14 max-sm:pr-3 max-sm:pl-3.5">
      {children ?? (
        <span className="shrink-0 pl-1 font-mono whitespace-nowrap text-meta text-text-2">
          <TaskKey task={task} />
        </span>
      )}
      <div className="ml-auto flex shrink-0 items-center gap-0.5">
        {actions}
        <DisplayControl task={task} />
        {!full && (
          <SheetClose
            render={
              <Button
                variant="ghost"
                square
                aria-label={t("common.close")}
                title={t("webUi.closeEsc")}
                className="-mr-1 max-sm:size-11 pointer-coarse:size-11"
                icon={<IconClose />}
              />
            }
          />
        )}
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
        tone === "draft" &&
          "border border-dashed border-contrast/35 text-text-2",
        tone === "gold" && "tone-glut text-text",
        tone === "warn" && "items-start tone-bernstein text-text",
      )}
    >
      {children}
    </div>
  );
}

function PanelContent({ task }: { task: TaskDetail }) {
  const keyFor = useTaskKeyLookup(!!task.blockedBy?.length);
  const t = useT();
  const language = useLanguage();
  const me = useMe();
  const actors = useActors();
  const projects = useProjects();
  const timer = useTimer();
  const actions = useTaskActions();
  const apply = useApplyField();
  // Title and comments share one leave guard and its dialog.
  const text = useTextFields();
  // Paint the published reader with the panel while the editor loads.
  const [Description, setDescription] =
    useState<typeof import("./panel/Description").default>();
  useEffect(() => {
    void import("./panel/Description").then(
      (module) => setDescription(() => module.default),
      (error) => toast.error(errorText(error)),
    );
  }, []);
  const description = useRef<() => Promise<boolean>>(null);
  useLayoutEffect(
    () =>
      registerPanelFlush(task.num, async () => {
        if (description.current && !(await description.current())) {
          toast.error(t("webWiki.deineAenderungenSindNoch"));
          return false;
        }
        return text.fields.flush("title");
      }),
    [task.num, text.fields, t],
  );
  const finish = (action: typeof actions.complete) =>
    finishTask(task.num, () => action(task));
  const [field, setField] = useState<FieldKind | null>(null);
  const [addOpen, setAddOpen] = useState(false);
  const [addingTag, setAddingTag] = useState(false);
  const [addingLink, setAddingLink] = useState(false);
  const [blocking, setBlocking] = useState(false);
  const [editingOptions, setEditingOptions] = useState(false);
  const [answeringFreely, setAnsweringFreely] = useState(false);
  useEffect(() => {
    const check = () => {
      if (!takeBlockerRequest(task.num)) return;
      setBlocking(true);
    };
    check();
    return onBlockerRequest(check);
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
  const showSide = showsSides(project) && !!task.side;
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
    (showsSides(project) && !showSide) ||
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
          : finish(actions.complete),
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
    () => (draft ? finish(actions.approve) : setField("assignee")),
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
          label={t(fieldKey[kind])}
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
          label: t("webTasks.approveOpen"),
          icon: <IconCheck size={14} />,
          shortcut: "task.assign",
          onSelect: () => finish(actions.approve),
        },
        {
          label: t("webTasks.discard"),
          icon: <IconTrash size={14} />,
          shortcut: "task.done",
          tone: "danger",
          onSelect: () => actions.reject(task),
        },
      ]
    : trash
      ? [
          {
            label: t("webTasks.restoreFromTrash"),
            icon: <IconUndo size={14} />,
            onSelect: () =>
              void actions.restore(task, "", "backlog").catch(() => {}),
          },
        ]
      : [
          ...(task.status === "doing"
            ? [
                {
                  label: t("webTasks.pauseOpen"),
                  icon: <IconPause size={14} />,
                  shortcut: "task.start" as const,
                  onSelect: () =>
                    actions.setStatus(task, "todo", t("webTasks.paused")),
                },
              ]
            : [
                {
                  label: t("webTasks.startInProgress"),
                  icon: <IconPlay size={14} />,
                  shortcut: "task.start" as const,
                  onSelect: () =>
                    actions.setStatus(task, "doing", t("webTasks.started")),
                },
                {
                  label: t("labels.statusTodo"),
                  icon: <StateRing state="open" size={14} />,
                  disabled: task.status === "todo",
                  onSelect: () =>
                    actions.setStatus(
                      task,
                      "todo",
                      done ? t("webTasks.reopened") : t("webTasks.setToOpen"),
                    ),
                },
              ]),
          ...(task.blocker
            ? [
                {
                  label: t("webTasks.removeBlocker"),
                  icon: <IconCheck size={14} />,
                  onSelect: () => actions.unblock(task),
                },
                {
                  label: t("webTasks.editBlockerEllipsis"),
                  icon: <IconBlock size={14} />,
                  onSelect: () => setBlocking(true),
                },
              ]
            : [
                {
                  label: t("webTasks.blockedEllipsis"),
                  icon: <IconBlock size={14} />,
                  onSelect: () => setBlocking(true),
                },
              ]),
          {
            label: t("labels.statusBacklog"),
            icon: <IconBacklog size={14} />,
            shortcut: "task.backlog",
            disabled: task.status === "backlog",
            onSelect: () => actions.toBacklog(task),
          },
          "separator",
          {
            label:
              review && canApprove
                ? t("webTasks.approveAndDone")
                : t("labels.statusDone"),
            icon: <StateRing state="done" size={14} />,
            shortcut: "task.done",
            disabled: done || (review && !canApprove),
            onSelect: () => finish(actions.complete),
          },
          {
            label: t("webTasks.toTrash"),
            icon: <IconTrash size={14} />,
            tone: "danger",
            onSelect: () => actions.toTrash(task),
          },
        ];

  const display = useTaskDisplay(task);
  const moreItems: MenuEntry[] = [
    {
      label: display.label,
      shortcut: "task.fullPage",
      onSelect: display.toggle,
    },
    ...(!draft && !closed
      ? [
          {
            label: t("webTasks.scheduleForDay"),
            icon: <IconToday size={14} />,
            shortcut: "task.plan" as const,
            onSelect: () => setField("plan"),
          },
          {
            label: t("webTasks.changeDueDate"),
            icon: <IconCalendar size={14} />,
            onSelect: () => setField("due"),
          },
        ]
      : []),
    ...(canTime
      ? [
          {
            label: myTimer ? t("webTasks.timerStop") : t("webTasks.timerStart"),
            icon: myTimer ? <IconPause size={14} /> : <IconClock size={14} />,
            onSelect: () => {
              if (myTimer) timer?.stop();
              else
                void timer
                  ?.start({ task: task.num, label: task.title })
                  .catch((error) => toast.error(errorText(error, language)));
            },
          },
        ]
      : []),
    ...(timer && !draft && !trash
      ? [
          {
            label: t("webTasks.logTime"),
            icon: <IconClock size={14} />,
            onSelect: () => timer.openLine(`${taskId(task)} `),
          },
        ]
      : []),
    ...(["todo", "backlog", "doing"].includes(task.status) &&
    task.assignee === me.handle
      ? [
          {
            label: t("webTasks.backToPinboard"),
            icon: <IconPin size={14} />,
            onSelect: () => actions.release(task),
          },
        ]
      : []),
    "separator",
    {
      label: task.options?.length
        ? t("webTasks.editAnswerOptions")
        : t("webTasks.answerOptions"),
      icon: <span className="font-mono text-[11px]">1·2</span>,
      onSelect: () => setEditingOptions(true),
    },
    "separator",
    {
      label: t("webTasks.toTrash"),
      icon: <IconTrash size={14} />,
      tone: "danger",
      disabled: trash || draft,
      onSelect: () => actions.toTrash(task),
    },
  ];

  const startable = ["todo", "backlog", "doing"].includes(task.status);
  const blocker = blockerText(t, task, keyFor);
  const statusText =
    (blocker || task.decision?.stage === "waiting") && !closed
      ? t("webViews.blocked")
      : t(statusShortKey[task.status]);

  return (
    <>
      {/* The project's light falls in from the top corner. */}
      <span
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 top-0 h-72 bg-[radial-gradient(80%_100%_at_85%_-20%,color-mix(in_oklab,var(--h)_30%,transparent),transparent_72%)] glass:hidden [:root[data-surface=plain]_&]:hidden"
        style={
          {
            "--h": project ? projects.hue(project.slug) : "var(--color-strom)",
          } as CSSProperties
        }
      />
      <PanelHeader
        task={task}
        actions={
          <Menu
            label={t("webTasks.moreActions")}
            trigger={
              <Button
                variant="ghost"
                square
                aria-label={t("webTasks.moreActions")}
                className="max-sm:size-11 pointer-coarse:size-11"
                icon={<IconMore />}
              />
            }
            items={moreItems}
          />
        }
      >
        <div className="task-status flex min-w-0 items-center gap-1.5">
          {/* Dedicated, unmistakable done ring — separate from the status dropdown. */}
          {!draft && !trash && (
            <button
              type="button"
              disabled={review && !canApprove}
              aria-label={
                done
                  ? t("webTasks.reopen")
                  : review
                    ? canApprove
                      ? t("webTasks.approveAndCompleteAria")
                      : t("labels.statusReview")
                    : t("webTasks.markDone")
              }
              title={
                done
                  ? t("webTasks.reopen")
                  : review && !canApprove
                    ? t("webTasks.ownerOnlyBigHint")
                    : t("webTasks.markDoneShortcut")
              }
              onClick={() =>
                done
                  ? actions.setStatus(task, "todo", t("webTasks.reopened"))
                  : finish(actions.complete)
              }
              className="press -ml-1 grid size-9 shrink-0 place-items-center rounded-full outline-none transition-colors duration-150 focus-visible:outline-solid disabled:opacity-45 hover-fine:enabled:bg-fill-2 max-sm:size-11 pointer-coarse:size-11"
            >
              <StateRing state={done ? "done" : ringState(task)} size={20} />
            </button>
          )}
          {/* Real status control with all states one step away. */}
          <Menu
            align="start"
            label={t("webTasks.changeStatus")}
            trigger={
              <button
                type="button"
                aria-label={t("webTasks.statusAria", { status: statusText })}
                className={cx(
                  "press flex h-8 min-w-0 items-center gap-1.5 glass-chip rounded-full pr-2.5 pl-3 text-meta font-semibold outline-none transition-[background-color,transform] duration-150 ease-out focus-visible:outline-solid hover-fine:bg-fill-3 data-[popup-open]:tone-strom max-sm:h-11 max-sm:pr-3 max-sm:pl-3 pointer-coarse:h-11",
                  blocker && !closed && "text-bernstein",
                  review && !blocker && "text-glut-ink-soft",
                )}
              >
                <span className="truncate">{statusText}</span>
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
              title={
                task.status === "doing"
                  ? t("webTasks.pauseShortcut")
                  : t("webTasks.startShortcut")
              }
              icon={
                task.status === "doing" ? (
                  <IconPause size={14} />
                ) : (
                  <IconPlay size={14} />
                )
              }
              className="min-w-20 max-sm:h-11 pointer-coarse:h-11 max-[380px]:size-11 max-[380px]:min-w-0 max-[380px]:px-0"
              onClick={() => actions.toggleStart(task)}
            >
              <span className="max-[380px]:sr-only">
                {task.status === "doing"
                  ? t("webTasks.pause")
                  : t("webTasks.start")}
              </span>
            </Button>
          )}
          <span className="task-key shrink-0 pl-1 font-mono whitespace-nowrap text-meta text-text-3 max-sm:hidden">
            <TaskKey task={task} />
          </span>
        </div>
      </PanelHeader>

      <TaskSections>
        <div
          className={cx(
            "flex items-center gap-2",
            !task.routine && !task.contact && "sm:hidden",
          )}
        >
          <span className="hidden font-mono text-[12px] text-text-3 max-sm:inline">
            <TaskKey task={task} />
          </span>
          {task.routine && (
            <Link
              to="/"
              search={{ routinen: true, t: undefined }}
              className="truncate text-meta text-text-2 pointer-coarse:content-center pointer-coarse:min-h-10 underline decoration-line-strong underline-offset-4"
            >
              {t("webTasks.fromRoutine", { title: task.routine.title })}
            </Link>
          )}
          {task.contact && (
            <Link
              to="/projekte/$slug"
              params={{ slug: task.contact.project }}
              search={{ tab: "crm", kontakt: task.contact.id, t: undefined }}
              className="truncate text-meta text-text-2 pointer-coarse:content-center pointer-coarse:min-h-10 underline decoration-line-strong underline-offset-4"
            >
              {t("crm.stepOf", { name: task.contact.name })}
            </Link>
          )}
        </div>

        <div className="flex flex-col gap-1.5">
          {text.dialog}
          <InlineText
            fields={text.fields}
            name="title"
            label={t("webTasks.titleLabel")}
            value={task.title}
            placeholder={t("webTasks.titleLabel")}
            onSave={(title) =>
              actions.update(task, { title }, { inline: true })
            }
            className="text-panel font-semibold tracking-[-0.018em] text-balance"
          />
          {Description ? (
            <Description key={task.id} ref={description} task={task} />
          ) : (
            <div className="py-1 text-body text-text-2">
              <StaticText
                source={task.body || t("webTasks.descriptionPlaceholder")}
                compact={false}
                flattenTables={false}
              />
            </div>
          )}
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
                  {
                    undoLabel: t("webTasks.answerOptionsChanged"),
                    inline: true,
                  },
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
            <span className="flex-1 max-sm:basis-full">
              {creator
                ? (() => {
                    const [before, after] = t("webTasks.draftBy", {
                      actor: slot,
                    }).split(slot);
                    return (
                      <>
                        {before}
                        <ActorName actor={creator} className="text-text" />
                        {after}
                      </>
                    );
                  })()
                : t("labels.statusDraft")}
              <span className="block text-meta text-text-2">
                {t("webTasks.draftHint")}
              </span>
            </span>
            <Button
              size="sm"
              variant="primary"
              shortcut="task.assign"
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => finish(actions.approve)}
            >
              {t("webTasks.approve")}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => actions.reject(task)}
            >
              {t("webTasks.discard")} <Kbd shortcut="task.done" />
            </Button>
          </Banner>
        )}
        {review && (
          <Banner tone="gold">
            <span className="flex-1 font-semibold text-glut-ink-soft">
              {t("labels.statusReview")}
              {!canApprove && approver && (
                <span className="block text-meta font-normal text-text-2">
                  {t("webTasks.ownerOnlyBigDetail", { name: approver.name })}
                </span>
              )}
            </span>
            {canApprove && (
              <>
                <Button
                  size="sm"
                  variant="primary"
                  className="max-sm:h-11 pointer-coarse:h-11"
                  onClick={() => finish(actions.approve)}
                >
                  {t("webTasks.approve")}
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  className="max-sm:h-11 pointer-coarse:h-11"
                  onClick={() => actions.reject(task)}
                >
                  {t("webTasks.handBack")}
                </Button>
              </>
            )}
          </Banner>
        )}
        {trash && (
          <RestoreBanner
            onRestore={(status) => actions.restore(task, "", status)}
          />
        )}
        {expiring !== null && (
          <Banner tone={expiring <= 1 ? "gold" : "warn"}>
            <span className="min-w-0 flex-1 text-meta">
              <b className="font-semibold">
                {expiryPhrase(expiring, language)}
              </b>
            </span>
            <Button
              size="sm"
              variant="secondary"
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => void actions.extend(task)}
            >
              {t("webTasks.keepSevenDays")}
            </Button>
          </Banner>
        )}

        <Suggestions task={task} />
        <TaskDispatch task={task} />
        <RunAcknowledgement task={task.num} uncertain={task.uncertainRunId} />
        {task.decision && !closed && (
          <p className="text-meta font-medium text-bernstein break-words">
            {decisionLabel(t, task.decision)}
          </p>
        )}

        {/* What it waits for; the links themselves are further down. */}
        {blocker && !task.blocker && !closed && (
          <p className="text-meta font-medium text-bernstein">{blocker}</p>
        )}

        {task.blocker && !blocking && (
          <Banner tone="warn">
            <IconBlock size={17} className="mt-[3px] shrink-0 text-bernstein" />
            <span className="min-w-0 flex-1 break-words">
              <b className="block text-[14px] font-semibold text-bernstein">
                {t("webViews.blocked")}
              </b>
              {task.blocker}
            </span>
            <Button
              size="sm"
              variant="secondary"
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => actions.unblock(task)}
            >
              {t("webTasks.resolved")}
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
        <div data-task-fields className="flex flex-col gap-2">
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
                      ? t("webTasks.assigneeWithValue", {
                          name:
                            assignee.kind === "agent"
                              ? assignee.handle
                              : assignee.name,
                        })
                      : t("labels.fieldAssignee")
                  }
                  className="press inline-flex h-[30px] max-w-full shrink-0 items-center gap-1.5 glass-chip rounded-full pr-3 pl-1.5 text-meta font-medium text-text outline-none transition-[background-color,box-shadow,transform] duration-150 ease-out hover-fine:bg-fill-3 focus-visible:outline-solid data-[popup-open]:tone-strom max-sm:h-11 max-sm:pr-4 max-sm:pl-2 max-sm:text-body pointer-coarse:h-11"
                >
                  {assignee ? (
                    <Avatar
                      actor={assignee}
                      size="xs"
                      me={assignee.handle === me.handle}
                    />
                  ) : (
                    <span className="grid size-5 shrink-0 place-items-center rounded-full border border-dashed border-contrast/35 text-text-2">
                      <IconUser size={12} />
                    </span>
                  )}
                  <span className="truncate">
                    {assignee ? (
                      <ActorName actor={assignee} />
                    ) : (
                      t("webTasks.noOneYet")
                    )}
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
                task.side && t(sideKey[task.side]),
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
                task.plannedOn
                  ? t("webTasks.plannedDot", {
                      date: dueLabel(task.plannedOn, undefined, language),
                    })
                  : null,
                <IconToday size={14} />,
              )}
            {showDue &&
              chip(
                "due",
                task.dueOn
                  ? t("webTasks.dueDot", {
                      date: dueLabel(task.dueOn, undefined, language),
                    })
                  : null,
                <IconCalendar size={14} />,
              )}
            {showPriority &&
              chip(
                "priority",
                t(priorityKey[task.priority]),
                <IconFlag size={14} />,
                task.priority === "high"
                  ? "[&>span:first-child]:text-glut"
                  : undefined,
              )}
            {showWeight && chip("weight", t(weightKey[task.weight]), null)}
            <EnabledTaskTime task={task} />
            <TaskFields task={task} />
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
                  aria-label={t("webTasks.add")}
                  title={t("webTasks.addFieldHint")}
                  className="press inline-flex size-[30px] shrink-0 items-center justify-center glass-chip rounded-full text-text-2 outline-none transition-[background-color,color,transform] duration-150 ease-out hover-fine:bg-fill-3 hover-fine:text-text focus-visible:outline-solid data-[popup-open]:tone-strom data-[popup-open]:text-text max-sm:size-11 pointer-coarse:size-11"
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
                      label={t("webTasks.scheduleForDay")}
                      shortcut="task.plan"
                      onClick={() => setField("plan")}
                    />
                  )}
                  {!showDue && (
                    <AddMenuItem
                      icon={<IconCalendar size={14} />}
                      label={t("webTasks.dueDateEllipsis")}
                      onClick={() => setField("due")}
                    />
                  )}
                  {!showProject && (
                    <AddMenuItem
                      icon={<IconFolder size={14} />}
                      label={t("webTasks.projectEllipsis")}
                      shortcut="task.project"
                      onClick={() => setField("project")}
                    />
                  )}
                  {showsSides(project) && !showSide && (
                    <AddMenuItem
                      icon={<IconFolder size={14} />}
                      label={t("webTasks.sideEllipsis")}
                      onClick={() => setField("side")}
                    />
                  )}
                  {!showPriority && (
                    <AddMenuItem
                      icon={<IconFlag size={14} />}
                      label={t("webTasks.priorityEllipsis")}
                      shortcut="task.priority"
                      onClick={() => setField("priority")}
                    />
                  )}
                  {!showWeight && (
                    <AddMenuItem
                      icon={
                        <span className="font-mono text-[11px]">
                          {t("webTasks.weightGlyph")}
                        </span>
                      }
                      label={t("webTasks.weightEllipsis")}
                      onClick={() => setField("weight")}
                    />
                  )}
                  {hasHiddenFields && <div className="my-1 h-px bg-line" />}
                  {!draft && (
                    <AddMenuItem
                      icon={<IconPlus size={14} />}
                      label={t("webTasks.addTag")}
                      onClick={() => {
                        setAddOpen(false);
                        setAddingTag(true);
                      }}
                    />
                  )}
                  <AddMenuItem
                    icon={<IconLink size={14} />}
                    label={t("webTasks.linkTask")}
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
                            label={t("webTasks.timerStart")}
                            onClick={() => {
                              setAddOpen(false);
                              void timer
                                ?.start({ task: task.num, label: task.title })
                                .catch((error) =>
                                  toast.error(errorText(error, language)),
                                );
                            }}
                          />
                        )}
                        {timer && !draft && !trash && (
                          <AddMenuItem
                            icon={<IconClock size={14} />}
                            label={t("webTasks.logTime")}
                            onClick={() => {
                              setAddOpen(false);
                              timer.openLine(`${taskId(task)} `);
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
              {(() => {
                const [before, after] = t("webTasks.byActor", {
                  actor: slot,
                }).split(slot);
                return (
                  <>
                    {before}
                    <ActorName actor={creator} className="text-text-2" />
                    {after}
                  </>
                );
              })()}
            </p>
          )}
        </div>

        {/* Conversation immediately follows metadata; empty states stay hidden. */}
        <Comments task={task} fields={text.fields} />
        <Links
          task={task}
          adding={addingLink}
          onAddingChange={setAddingLink}
          hideEmptyButton
        />
        {!hasStand(task) && !draft && !trash && <TaskStand task={task} />}
        {/* These logs load independently. Keep them below the editing controls. */}
        <RequestLog task={task.num} />
        <TaskRunHistory task={task.num} />
        <History num={task.num} />
      </TaskSections>
      <CommentComposer
        fields={text.fields}
        num={task.num}
        placeholder={
          answeringFreely ? t("webTasks.freeAnswerPlaceholder") : undefined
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

/**
 * Getting a task back out of the trash is one click, and undoable. A failure
 * shows as a toast from the action runner.
 */
function RestoreBanner({
  onRestore,
}: {
  onRestore: (status: "todo" | "backlog") => Promise<unknown>;
}) {
  const t = useT();
  const restore = (status: "todo" | "backlog") =>
    void onRestore(status).catch(() => {});
  return (
    <Banner tone="draft">
      <span className="flex-1">{t("webTasks.inTrash")}</span>
      <Button
        size="sm"
        variant="secondary"
        icon={<IconUndo size={14} />}
        className="max-sm:h-11 pointer-coarse:h-11"
        onClick={() => restore("backlog")}
      >
        {t("webViews.restore")}
      </Button>
      <Button
        size="sm"
        variant="ghost"
        className="max-sm:h-11 pointer-coarse:h-11"
        onClick={() => restore("todo")}
      >
        {t("webViews.toToday")}
      </Button>
    </Banner>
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
  const t = useT();
  const language = useLanguage();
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
          setError(errorText(failure, language));
        }
      }}
    >
      <span className="relative">
        <Input
          autoFocus
          ref={textRef}
          aria-label={t("webTasks.whatBlocks")}
          className="pr-12 max-sm:pr-14"
          placeholder={t("webTasks.whatBlocks")}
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
          {t("webTasks.setBlocker")}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="max-sm:h-11 pointer-coarse:h-11"
          onClick={onCancel}
        >
          {t("webTasks.cancel")}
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
  const t = useT();
  const language = useLanguage();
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
          setError(errorText(failure, language));
        }
      }}
    >
      <h3 className="text-meta font-semibold text-text-2">
        {t("webTasks.answerOptions")}
      </h3>
      <label>
        <input
          type="checkbox"
          checked={multiple}
          onChange={(event) => setMultiple(event.target.checked)}
        />{" "}
        {t("webTasks.multipleChoice")}
      </label>
      {options.map((option, index) => (
        <Input
          // biome-ignore lint/suspicious/noArrayIndexKey: fixed slots
          key={index}
          aria-label={t("webTasks.optionNumber", { number: index + 1 })}
          placeholder={t("webTasks.optionNumber", { number: index + 1 })}
          value={option}
          maxLength={fieldLimits.answerOption}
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
          (filled.length === 1 ? t("webTasks.atLeastTwoOptions") : null)}
      </FieldMessage>
      <div className="flex gap-2">
        <Button
          type="submit"
          size="sm"
          variant="secondary"
          disabled={filled.length === 1}
          className="max-sm:h-11 pointer-coarse:h-11"
        >
          {t("webTasks.save")}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="max-sm:h-11 pointer-coarse:h-11"
          onClick={onCancel}
        >
          {t("webTasks.cancel")}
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
  const t = useT();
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
          ? t("webTasks.yourAnswer")
          : canAnswer
            ? askerName
              ? t("webTasks.waitingForDecision", { name: askerName })
              : t("webTasks.yourDecision")
            : t("webTasks.openQuestion")}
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
                      ? "bg-strom/18 text-text shadow-[inset_0_0_0_1.5px_color-mix(in_oklab,var(--color-strom)_70%,transparent)]"
                      : "glass-chip text-text hover-fine:bg-fill-3 disabled:opacity-60",
                    sent && !chosen && "opacity-40",
                  )}
                >
                  <Kbd keys={[String(index + 1)]} />
                  <span className="min-w-0 flex-1">{option}</span>
                  <IconCheck
                    size={16}
                    className={cx(
                      "shrink-0 text-strom",
                      !chosen && "invisible",
                    )}
                  />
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
            {t("webTasks.somethingElse")}
          </button>
        )}
      </div>
      {answered && askerName && asker && asker.id !== me.id && (
        <p role="status" className="text-meta text-text-2">
          {(() => {
            const [before, after] = t("webTasks.answerSentTo", {
              name: slot,
            }).split(slot);
            return (
              <>
                {before}
                <span className="text-text">{askerName}</span>
                {after}
              </>
            );
          })()}
          {asker.kind === "agent" && t("webTasks.agentContinuing")}
        </p>
      )}
    </section>
  );
}

function EnabledTaskTime(props: Parameters<typeof TaskTime>[0]) {
  return useAreaOn("time") ? <TaskTime {...props} /> : null;
}
