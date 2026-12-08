import { useSearch } from "@tanstack/react-router";
import { type ReactNode, useEffect, useState } from "react";
import { useShortcut } from "../keyboard/registry";
import { ApiError, errorText } from "../lib/api";
import { useActors, useMe, useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { ActorName, Avatar } from "../ui/Avatar";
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
import { TaskRunHistory } from "./AgentRuns";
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
import {
  type FieldKind,
  fieldLabel,
  PickerCommand,
  useApplyField,
} from "./pickers";
import { useTask } from "./queries";
import { TaskCheck } from "./TaskRow";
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
    <div className="flex h-14 shrink-0 items-center gap-2 border-b border-line px-5">
      {children ?? (
        <span className="shrink-0 font-mono whitespace-nowrap text-meta text-text-3">
          {taskId(num)}
        </span>
      )}
      <div className="ml-auto flex items-center gap-1">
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
        "flex flex-wrap items-center gap-x-3 gap-y-2 rounded-card border px-3.5 py-3 text-meta",
        tone === "draft" && "border-dashed border-text-3/60 text-text-2",
        tone === "gold" && "metal-ring border-transparent text-text",
        tone === "warn" && "border-warn/30 bg-warn/[0.06] text-text",
      )}
      data-metal={tone === "gold" ? "gold" : undefined}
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
      if (option && canAnswer && !closed) actions.answer(task, option);
    },
    on,
  );

  const chip = (kind: FieldKind, value: ReactNode, icon: ReactNode) => (
    <Popover
      key={kind}
      open={field === kind}
      onOpenChange={(open) => setField(open ? kind : null)}
      className="w-72 overflow-hidden"
      trigger={<FieldChip label={fieldLabel[kind]} value={value} icon={icon} />}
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
        <TaskCheck
          status={task.status}
          done={task.status === "done"}
          label={
            task.status === "done" ? "Wieder öffnen" : "Als erledigt markieren"
          }
          onClick={() =>
            draft
              ? undefined
              : task.status === "done"
                ? actions.setStatus(task, "todo", "Wieder geöffnet")
                : actions.complete(task)
          }
        />
        <span className="ml-1 shrink-0 font-mono whitespace-nowrap text-meta text-text-3">
          {taskId(task.num)}
        </span>
        <span className="text-meta text-text-2">
          {statusLabel[task.status]}
        </span>
      </PanelHeader>

      <div className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto overscroll-contain px-5 pt-5 pb-8">
        <div className="flex flex-col gap-1">
          <InlineText
            label="Titel"
            value={task.title}
            placeholder="Titel"
            onSave={(title) =>
              actions.update(task, { title }, { inline: true })
            }
            className="text-panel font-medium"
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
          {creator && (
            <p className="mt-1 flex items-center gap-1.5 text-[12px] text-text-3">
              von <ActorName actor={creator} className="text-text-2" />
            </p>
          )}
        </div>
        {task.voiceFileId && task.sourceId && (
          <VoiceMemo
            fileId={task.voiceFileId}
            sourceId={task.sourceId}
            num={task.num}
          />
        )}

        <div className="flex flex-wrap gap-1.5">
          {chip(
            "assignee",
            assignee && (
              <span className="flex items-center gap-1.5">
                <Avatar actor={assignee} size="xs" className="-ml-1" />
                {assignee.kind === "agent" ? assignee.handle : assignee.name}
              </span>
            ),
            assignee ? null : <IconUser size={14} />,
          )}
          {chip("project", project?.name, <IconFolder size={14} />)}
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
            task.priority === "high" ? (
              <MetalFill
                kind="gold"
                className="block h-3 w-[3px] rounded-full"
              />
            ) : null,
          )}
          {chip(
            "due",
            task.dueOn && dueLabel(task.dueOn),
            <IconCalendar size={14} />,
          )}
        </div>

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
            </span>
            <Button
              size="sm"
              variant="secondary"
              onClick={() => actions.approve(task)}
            >
              Freigeben <Kbd shortcut="task.assign" />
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
            <span className="flex-1 text-gold">Wartet auf Freigabe</span>
            {canApprove && (
              <>
                <Button
                  size="sm"
                  variant="secondary"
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
            <IconBlock size={14} className="shrink-0 text-warn" />
            <span className="min-w-0 flex-1 break-words">
              <span className="sr-only">Blockiert: </span>
              {task.blocker}
            </span>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => actions.unblock(task)}
            >
              Aufheben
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

        {editingOptions ? (
          <OptionsForm
            initial={task.options ?? []}
            onCancel={() => setEditingOptions(false)}
            onSave={async (options) => {
              await actions.update(
                task,
                { options },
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
              className="text-eyebrow font-medium uppercase text-text-3"
            >
              {task.answer ? "Antwort" : "Antwort wählen"}
            </h3>
            <div className="grid gap-2">
              {task.options.map((option, index) => {
                const chosen = task.answer === option;
                return (
                  <button
                    key={option}
                    type="button"
                    disabled={!canAnswer || closed}
                    aria-pressed={chosen}
                    onClick={() => actions.answer(task, option)}
                    className={cx(
                      "press flex min-h-12 items-center gap-3 rounded-card border px-4 py-2.5 text-left text-body outline-none transition-[background-color,border-color] duration-150 focus-visible:ring-2 focus-visible:ring-chrome/50 disabled:cursor-not-allowed",
                      chosen
                        ? "border-white/30 bg-white/[0.08] text-text"
                        : "border-line-strong bg-white/[0.02] text-text hover-fine:border-white/25 hover-fine:bg-white/[0.05] disabled:opacity-60",
                    )}
                  >
                    <Kbd keys={[String(index + 1)]} />
                    <span className="flex-1">{option}</span>
                    {chosen && (
                      <span className="text-meta text-text-2">gewählt</span>
                    )}
                  </button>
                );
              })}
            </div>
          </section>
        ) : null}

        <Suggestions task={task} />
        <Links task={task} />
        <TaskRunHistory task={task.num} />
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
  onSave,
  onCancel,
}: {
  initial: string[];
  onSave: (options: string[] | null) => Promise<void>;
  onCancel: () => void;
}) {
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
          await onSave(filled.length ? filled : null);
        } catch (failure) {
          setError(errorText(failure));
        }
      }}
    >
      <h3 className="text-eyebrow font-medium uppercase text-text-3">
        Antwortoptionen
      </h3>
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
