import { Link, useSearch } from "@tanstack/react-router";
import { type CSSProperties, type ReactNode, useEffect, useState } from "react";
import { TaskDispatch } from "../agents/Workers";
import { RequestLog } from "../inbox/RequestCards";
import { useShortcut } from "../keyboard/registry";
import { ApiError, errorText } from "../lib/api";
import { useAreaOn } from "../shell/areas";
import { useActors, useMe, useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { TaskTime } from "../time/TaskTime";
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
  IconClose,
  IconFlag,
  IconFolder,
  IconMore,
  IconPause,
  IconPin,
  IconPlay,
  IconTrash,
  IconUser,
  WeightGlyph,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { Menu, Popover } from "../ui/Menu";
import { MetalFill } from "../ui/Metal";
import { MultipleChoice } from "../ui/MultipleChoice";
import { ringState, StateRing } from "../ui/StateRing";
import { RunAcknowledgement, TaskRunHistory } from "./AgentRuns";
import { useTaskActions } from "./actions";
import {
  dueLabel,
  priorityLabel,
  sideLabel,
  statusLabel,
  type TaskDetail,
  taskId,
  weightLabel,
} from "./model";
import { CommentComposer, Comments, Suggestions } from "./panel/Comments";
import { InlineText } from "./panel/Editors";
import { History } from "./panel/History";
import { Links } from "./panel/Links";
import { TaskStand } from "./panel/Stand";
import { TaskTags } from "./panel/Tags";
import {
  type FieldKind,
  fieldLabel,
  PickerCommand,
  useApplyField,
} from "./pickers";
import { useTask } from "./queries";
import { VoiceMemo } from "./VoiceMemo";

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
    <div className="relative flex h-[60px] shrink-0 items-center gap-2.5 pr-5 pl-[18px] max-sm:h-14">
      {children ?? (
        <span className="shrink-0 pl-1 font-mono whitespace-nowrap text-meta text-text-2">
          {taskId(num)}
        </span>
      )}
      <div className="ml-auto flex items-center gap-0.5">
        {actions}
        <SheetClose
          render={
            <Button
              variant="ghost"
              square
              aria-label="Schließen"
              title="Schließen (Esc)"
              className="-mr-2"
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
  const actions = useTaskActions();
  const apply = useApplyField();
  const [field, setField] = useState<FieldKind | null>(null);
  const [blocking, setBlocking] = useState(false);
  const [editingOptions, setEditingOptions] = useState(false);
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
  const closed = task.status === "done" || task.status === "trash";
  const canApprove = review && (task.weight !== "big" || me.role === "owner");
  const approver = actors.humans.find((actor) => actor.role === "owner");
  const canAnswer = !task.assignee || task.assignee === me.handle;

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
  useShortcut("task.backlog", () => !draft && actions.toBacklog(task), on);
  useShortcut(
    "task.assign",
    () => (draft ? actions.approve(task) : setField("assignee")),
    on,
  );
  useShortcut("task.priority", () => setField("priority"), on);
  useShortcut("task.project", () => setField("project"), on);
  useShortcut(
    "task.answer",
    (event) => {
      const option = task.options?.[Number(event.key) - 1];
      if (option && !task.multiple && canAnswer && !closed)
        actions.answer(task, option);
    },
    on,
  );

  const chip = (
    kind: FieldKind,
    value: ReactNode,
    icon: ReactNode,
    className?: string,
  ) => (
    <Popover
      key={kind}
      open={field === kind}
      onOpenChange={(open) => setField(open ? kind : null)}
      className="w-72 overflow-hidden"
      trigger={
        <FieldChip
          label={fieldLabel[kind]}
          value={value}
          icon={icon}
          className={className}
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
                icon={<IconMore />}
              />
            }
            items={[
              {
                label: task.status === "doing" ? "Pausieren" : "Starten",
                icon:
                  task.status === "doing" ? (
                    <IconPause size={14} />
                  ) : (
                    <IconPlay size={14} />
                  ),
                shortcut: "task.start",
                disabled: draft || closed,
                onSelect: () => actions.toggleStart(task),
              },
              {
                label: "In den Backlog",
                icon: <IconBacklog size={14} />,
                shortcut: "task.backlog",
                disabled: draft || task.status === "backlog",
                onSelect: () => actions.toBacklog(task),
              },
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
                label: task.blocker ? "Blocker ändern" : "Blocker setzen",
                icon: <IconBlock size={14} />,
                onSelect: () => setBlocking(true),
              },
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
                disabled: task.status === "trash" || draft,
                onSelect: () => actions.toTrash(task),
              },
            ]}
          />
        }
      >
        {/* The whole pill is the ring's button: click or Tab + Enter. */}
        <button
          type="button"
          disabled={draft}
          aria-label={`${task.blocker && !closed ? "Blockiert" : statusLabel[task.status]}: ${
            task.status === "done" ? "wieder öffnen" : "als erledigt markieren"
          }`}
          title={
            draft
              ? undefined
              : task.status === "done"
                ? "Wieder öffnen"
                : "Als erledigt markieren"
          }
          onClick={() =>
            task.status === "done"
              ? actions.setStatus(task, "todo", "Wieder geöffnet")
              : actions.complete(task)
          }
          className={cx(
            "flex h-8 shrink-0 items-center gap-1 rounded-full bg-fill-2 pr-3.5 pl-[13px] text-meta font-semibold shadow-[inset_0_0_0_1px_var(--color-line),inset_0_1px_0_rgb(255_255_255/0.12)] outline-none [--ring:18px] focus-visible:outline-solid hover-fine:enabled:bg-fill-3",
            task.blocker && !closed && "text-bernstein",
          )}
        >
          <StateRing
            state={task.status === "done" ? "done" : ringState(task)}
          />
          <span aria-hidden="true" className="pl-1.5">
            {task.blocker && !closed ? "Blockiert" : statusLabel[task.status]}
          </span>
        </button>
        <span className="shrink-0 font-mono whitespace-nowrap text-meta text-text-2">
          {taskId(task.num)}
        </span>
      </PanelHeader>

      <div className="relative flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto overscroll-contain px-6 pt-2 pb-8 max-sm:px-5">
        {task.routine && (
          <Link
            to="/"
            search={{ routinen: true, t: undefined }}
            className="text-meta text-text-2 underline decoration-line-strong underline-offset-4"
          >
            Aus Routine {task.routine.title}
          </Link>
        )}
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
        <TaskStand task={task} />
        {task.voiceFileId && task.sourceId && (
          <VoiceMemo
            fileId={task.voiceFileId}
            sourceId={task.sourceId}
            num={task.num}
          />
        )}

        <div className="flex flex-wrap gap-x-5 gap-y-3">
          <Popover
            open={field === "assignee"}
            onOpenChange={(open) => setField(open ? "assignee" : null)}
            className="w-72 overflow-hidden"
            trigger={
              <button
                type="button"
                aria-label={
                  assignee
                    ? `${fieldLabel.assignee}: ${assignee.kind === "agent" ? assignee.handle : assignee.name}`
                    : fieldLabel.assignee
                }
                className="press -m-1.5 flex min-w-0 items-center gap-2.5 rounded-[14px] p-1.5 pr-3 text-left outline-none transition-colors duration-150 hover-fine:bg-fill-1 focus-visible:outline-solid data-[popup-open]:bg-strom/15"
              >
                {assignee ? (
                  <Avatar
                    actor={assignee}
                    size="lg"
                    me={assignee.handle === me.handle}
                  />
                ) : (
                  <span className="grid size-[38px] shrink-0 place-items-center rounded-full border border-dashed border-white/35 text-text-2">
                    <IconUser size={16} />
                  </span>
                )}
                <span className="min-w-0">
                  <span className="block truncate text-[14.5px] leading-[18px] font-semibold">
                    {assignee ? <ActorName actor={assignee} /> : "Noch niemand"}
                  </span>
                  <span className="block text-[12.5px] leading-[17px] text-text-2">
                    {assignee
                      ? closed
                        ? "hat es gemacht"
                        : "macht es"
                      : "liegt an der Pinnwand"}
                  </span>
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
          {creator && creator.handle !== assignee?.handle && (
            <div className="flex min-w-0 items-center gap-2.5">
              <Avatar
                actor={creator}
                size="lg"
                me={creator.handle === me.handle}
              />
              <span className="min-w-0">
                <span className="block truncate text-[14.5px] leading-[18px] font-semibold">
                  <ActorName actor={creator} />
                </span>
                <span className="block text-[12.5px] leading-[17px] text-text-2">
                  hat es angelegt
                </span>
              </span>
            </div>
          )}
        </div>

        <div className="-mt-1 flex flex-wrap gap-1.5">
          {chip(
            "project",
            project?.name,
            project ? (
              <Bead hue={projects.hue(project.slug)} />
            ) : (
              <IconFolder size={14} />
            ),
          )}
          {project?.tier === "produkt" &&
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
          {chip(
            "weight",
            weightLabel[task.weight],
            <WeightGlyph weight={task.weight} />,
          )}
          {chip(
            "priority",
            priorityLabel[task.priority],
            <IconFlag size={14} />,
            task.priority === "high"
              ? "bg-glut/15 text-[#ffd9cd] shadow-[inset_0_0_0_1px_rgb(255_111_74/0.45)] [&>span:first-child]:text-glut"
              : undefined,
          )}
          {chip(
            "due",
            task.dueOn && dueLabel(task.dueOn),
            <IconCalendar size={14} />,
          )}
        </div>
        <TaskTags task={task} readOnly={draft} />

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
              onClick={() => actions.approve(task)}
            >
              Freigeben
            </Button>
            <Button
              size="sm"
              variant="ghost"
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
                  onClick={() => actions.approve(task)}
                >
                  Freigeben
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => actions.reject(task)}
                >
                  Zurückgeben
                </Button>
              </>
            )}
          </Banner>
        )}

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

        <EnabledTaskTime task={task} />

        {editingOptions ? (
          <OptionsForm
            initial={task.options ?? []}
            initialMultiple={task.multiple}
            onCancel={() => setEditingOptions(false)}
            onSave={async (options, multiple) => {
              await actions.update(
                task,
                { options, multiple },
                { undoLabel: "Antwortoptionen geändert", inline: true },
              );
              setEditingOptions(false);
            }}
          />
        ) : task.options?.length ? (
          <section
            aria-labelledby="answer-heading"
            className="flex flex-col gap-2"
          >
            <h3
              id="answer-heading"
              className="text-meta font-semibold text-text-2"
            >
              {task.answer ? "Antwort" : "Antwort wählen"}
            </h3>
            <div className="grid gap-2">
              {task.multiple ? (
                <MultipleChoice
                  key={JSON.stringify([task.id, task.options, task.selections])}
                  options={task.options}
                  initial={task.selections}
                  disabled={!canAnswer || closed}
                  onSave={(values) => actions.answer(task, values)}
                />
              ) : (
                task.options.map((option, index) => {
                  const chosen = task.answer === option;
                  return (
                    <button
                      key={option}
                      type="button"
                      disabled={!canAnswer || closed}
                      aria-pressed={chosen}
                      onClick={() => actions.answer(task, option)}
                      className={cx(
                        "press flex min-h-12 items-center gap-3 rounded-[16px] px-4 py-2.5 text-left text-body font-medium outline-none transition-[background-color,box-shadow] duration-150 focus-visible:outline-solid disabled:cursor-not-allowed",
                        chosen
                          ? "bg-strom/18 text-text shadow-[inset_0_0_0_1.5px_rgb(111_157_255/0.7)]"
                          : "bg-fill-1 text-text shadow-[inset_0_0_0_1px_var(--color-line),inset_0_1px_0_rgb(255_255_255/0.08)] hover-fine:bg-fill-3 disabled:opacity-60",
                      )}
                    >
                      <Kbd keys={[String(index + 1)]} />
                      <span className="flex-1">{option}</span>
                      {chosen && (
                        <span className="text-meta text-text-2">gewählt</span>
                      )}
                    </button>
                  );
                })
              )}
            </div>
          </section>
        ) : null}

        <Suggestions task={task} />
        <Links task={task} />
        <TaskDispatch task={task} />
        <RunAcknowledgement task={task.num} uncertain={task.uncertainRunId} />
        <TaskRunHistory task={task.num} />
        <RequestLog task={task.num} />
        <Comments task={task} />
        <History num={task.num} />
      </div>
      <CommentComposer num={task.num} />
    </>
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
      <Input
        autoFocus
        aria-label="Was blockiert?"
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
      <FieldMessage>{error}</FieldMessage>
      <div className="flex gap-2">
        <Button
          type="submit"
          size="sm"
          variant="secondary"
          disabled={!text.trim()}
        >
          Blocker setzen
        </Button>
        <Button size="sm" variant="ghost" onClick={onCancel}>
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
        >
          Speichern
        </Button>
        <Button size="sm" variant="ghost" onClick={onCancel}>
          Abbrechen
        </Button>
      </div>
    </form>
  );
}

function EnabledTaskTime(props: Parameters<typeof TaskTime>[0]) {
  return useAreaOn("time") ? <TaskTime {...props} /> : null;
}
