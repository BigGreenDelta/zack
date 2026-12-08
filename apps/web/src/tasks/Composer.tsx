import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useLocation } from "@tanstack/react-router";
import {
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useMac } from "../keyboard/registry";
import { errorText, op, opKey } from "../lib/api";
import { uploadFile } from "../lib/upload";
import { useActors, useMe, useProjects } from "../shell/data";
import { useOpenTask, useShell } from "../shell/shell-state";
import { terms } from "../shell/terms";
import { Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { Button, kbdOnChrome } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, field as fieldStyle, Textarea } from "../ui/Input";
import { IconBacklog, IconFlag, IconPlus, WeightGlyph } from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { MetalFill } from "../ui/Metal";
import { usePhone } from "../ui/media";
import { takeBottom, toast } from "../ui/Toast";
import { Tooltip } from "../ui/Tooltip";
import { priorityLabel, sideLabel, taskId, weightLabel } from "./model";
import {
  type FieldKind,
  fieldLabel,
  NONE,
  type PickerOption,
  type PickerValues,
  usePickerOptions,
} from "./pickers";
import {
  activeToken,
  cutToken,
  extractTokens,
  type TokenField,
} from "./tokens";

import { VoiceRecorder } from "./VoiceRecorder";

type Fields = Required<
  Pick<PickerValues, "project" | "side" | "weight" | "priority">
> & {
  /** `undefined` = me (the server default), `null` = nobody. */
  assignee: string | null | undefined;
};
export const primaryComposerFields = [
  "assignee",
  "project",
  "side",
  "weight",
  "priority",
] as const;
type TabField = (typeof primaryComposerFields)[number];
/** Tokens apply in this order, so a typed side survives a typed project. */
const tokenOrder: TokenField[] = ["project", "side", "assignee", "priority"];

function filterOptions(options: PickerOption[], query: string) {
  const q = query.trim().toLowerCase();
  if (!q) return options;
  return options.filter((option) =>
    [option.label, option.value, ...(option.keywords ?? [])].some((text) =>
      text.toLowerCase().includes(q),
    ),
  );
}

/** The option list shared by tokens and field chips. */
function OptionList({
  id,
  options,
  highlight,
  current,
  onPick,
}: {
  id: string;
  options: PickerOption[];
  highlight: number;
  current?: string;
  onPick: (option: PickerOption) => void;
}) {
  if (!options.length)
    return <p className="px-3 py-3 text-meta text-text-2">Nichts gefunden.</p>;
  return (
    <div
      id={id}
      role="listbox"
      className="flex max-h-56 flex-col overflow-y-auto overscroll-contain p-1"
    >
      {options.map((option, index) => (
        <div
          key={option.value}
          id={`${id}-${index}`}
          role="option"
          tabIndex={-1}
          aria-selected={index === highlight}
          aria-disabled={option.disabled}
          onPointerDown={(event) => {
            event.preventDefault();
            if (!option.disabled) onPick(option);
          }}
          className={cx(
            "flex h-9 shrink-0 items-center gap-2.5 rounded-[10px] px-3 text-[14.5px] text-text select-none pointer-coarse:h-11",
            index === highlight && "bg-fill-3",
            option.disabled && "opacity-40",
            option.indent && "pl-7",
          )}
        >
          {option.icon && (
            <span className="flex w-5 shrink-0 items-center justify-center">
              {option.icon}
            </span>
          )}
          <span className="flex-1 truncate">{option.label}</span>
          {option.group && (
            <span className="text-[12px] text-text-3">{option.group}</span>
          )}
          {option.hint && (
            <span className="text-[12px] text-text-2">{option.hint}</span>
          )}
          {option.value === current && (
            <span className="text-[12px] text-text-2">aktuell</span>
          )}
        </div>
      ))}
    </div>
  );
}

/** Brings a picker's options into view where the sheet scrolls (phones). */
const reveal = (element: HTMLElement | null) =>
  element?.scrollIntoView({ block: "nearest" });

/**
 * New task: a single input over glass. Enter creates, Ctrl/⌘+Enter creates
 * and stays open. Tab walks Wer, Projekt, Seite, Gewicht, Prio. Inline tokens
 * `@handle #projekt !hoch /sales` autocomplete while typing.
 */
export function Composer() {
  const { composer, closeComposer } = useShell();
  const path = useLocation({ select: (location) => location.pathname });
  return (
    <Dialog
      open={!!composer}
      onOpenChange={(open) => !open && closeComposer()}
      title="Neue Aufgabe"
      hideTitle
      placement="dock"
      // On a phone the sheet ends below the status bar and above the
      // keyboard; the fields scroll inside it.
      className="w-[min(680px,calc(100vw-32px))] rounded-[28px] max-sm:flex max-sm:max-h-[calc(100dvh-var(--keyboard)-var(--safe-top)-16px)] max-sm:flex-col sm:bottom-6"
    >
      {composer && (
        <ComposerForm
          seed={{
            pinnwand: path === "/pinnwand",
            backlog: path === "/backlog",
            ...composer,
          }}
          onClose={closeComposer}
        />
      )}
    </Dialog>
  );
}

function ComposerForm({
  seed,
  onClose,
}: {
  seed: {
    project?: string;
    side?: Fields["side"];
    pinnwand?: boolean;
    /** Opened on the Backlog: the task starts there, not on Heute. */
    backlog?: boolean;
    audio?: File;
  };
  onClose: () => void;
}) {
  const me = useMe();
  const actors = useActors();
  const projects = useProjects();
  useEffect(takeBottom, []);
  const client = useQueryClient();
  const openTask = useOpenTask();
  const mac = useMac();
  const phone = usePhone();
  const listId = useId();
  const titleRef = useRef<HTMLTextAreaElement>(null);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [audio, setAudio] = useState<File | null>(seed.audio ?? null);
  const [recording, setRecording] = useState(false);
  const [incomingAudio, setIncomingAudio] = useState({
    file: seed.audio,
    revision: 0,
  });
  if (seed.audio && seed.audio !== incomingAudio.file) {
    setIncomingAudio({
      file: seed.audio,
      revision: incomingAudio.revision + 1,
    });
    setAudio(seed.audio);
    setRecording(false);
  }
  const upload = useRef<{ audio: File; id: string } | null>(null);
  const [fields, setFields] = useState<Fields>({
    assignee: seed.pinnwand ? null : undefined,
    project: seed.project ?? null,
    side: seed.side ?? null,
    weight: "easy",
    priority: "mid",
  });
  /** Fields set through their chip picker; a typed token does not override them. */
  const [picked, setPicked] = useState<ReadonlySet<TabField>>(new Set());
  const [withOptions, setWithOptions] = useState(false);
  const [later, setLater] = useState(!!seed.backlog);
  const [multiple, setMultiple] = useState(false);
  const [answers, setAnswers] = useState(["", ""]);
  const [caret, setCaret] = useState(0);
  const [active, setActive] = useState<TabField | null>(null);
  const [query, setQuery] = useState("");
  const [hover, setHover] = useState({ list: "", index: 0 });
  const [error, setError] = useState<string | null>(null);

  const known = {
    handles: actors.list.map((a) => a.handle),
    projects: projects.list.map((p) => p.slug),
  };
  /** One field changed, with what follows from it (side, agents on hard tasks). */
  const derive = (
    current: Fields,
    field: TokenField | TabField,
    value: string | null,
  ): Fields => {
    const next = { ...current, [field]: value } as Fields;
    if (field === "project") {
      const project = value ? projects.bySlug.get(value) : undefined;
      // A product task defaults to the side the product focuses on.
      next.side =
        project?.tier === "produkt"
          ? (current.side ?? project.focus ?? "produkt")
          : null;
    }
    if (field === "weight" && value === "hard") {
      const who = next.assignee
        ? actors.byHandle.get(next.assignee)
        : undefined;
      if (who?.kind === "agent") next.assignee = undefined;
    }
    return next;
  };

  // Tokens typed in the title apply live; removing one restores the field,
  // and a field picked through its chip wins over a token.
  const parsed = extractTokens(title, known);
  const effective = tokenOrder
    .filter((field) => parsed.values[field] && !picked.has(field))
    .reduce(
      (current, field) => derive(current, field, parsed.values[field] ?? null),
      fields,
    );

  const product = effective.project
    ? projects.bySlug.get(effective.project)?.tier === "produkt"
    : false;
  const values: PickerValues = {
    ...effective,
    assignee: effective.assignee === undefined ? me.handle : effective.assignee,
  };

  const token = active ? null : activeToken(title, caret);
  const listField: FieldKind | null = token?.field ?? active;
  const pickerOptions = usePickerOptions(listField ?? "priority", values);
  const allOptions =
    listField === "assignee"
      ? pickerOptions.map((option) =>
          option.value === NONE ? { ...option, label: "Pinnwand" } : option,
        )
      : pickerOptions;
  const options = listField
    ? filterOptions(allOptions, token ? token.query : query).filter(
        (o) => !(token && o.value === NONE),
      )
    : [];
  // The highlight starts at the top whenever the list or its filter changes.
  const list = `${listField}:${token ? token.query : query}`;
  const highlight = hover.list === list ? hover.index : 0;
  const setHighlight = (index: number) => setHover({ list, index });

  const set = (field: TokenField | TabField, value: string | null) =>
    setFields((current) => derive(current, field, value));
  /** A value chosen through a chip picker. */
  const pick = (field: TabField, value: string | null) => {
    set(field, value);
    setPicked((current) => new Set(current).add(field));
  };

  // Where the caret goes after a token is accepted; applied before paint.
  const pendingCaret = useRef<number | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once the new title is rendered
  useLayoutEffect(() => {
    const position = pendingCaret.current;
    if (position === null) return;
    pendingCaret.current = null;
    titleRef.current?.setSelectionRange(position, position);
    setCaret(position);
  }, [title]);

  const acceptToken = (option: PickerOption) => {
    if (!token) return;
    set(token.field, option.value === NONE ? null : option.value);
    const next = cutToken(title, token.start, token.end);
    pendingCaret.current = next.caret;
    setTitle(next.text);
  };

  const create = useMutation({
    mutationFn: async ({
      input,
      audio,
    }: {
      input: Omit<Parameters<typeof op<"task.create">>[1], "title"> & {
        title: string;
      };
      audio: File | null;
    }) => {
      const { status, ...placement } = input;
      if (!audio) return op("task.create", input);
      if (upload.current?.audio !== audio) {
        const { id } = await uploadFile(audio);
        upload.current = { audio, id };
      }
      const task = await op("source.voice", {
        ...placement,
        title: input.title || undefined,
        body: input.body ?? undefined,
        fileId: upload.current.id,
      });
      // A voice memo is created open; on request it moves on to the Backlog.
      if (status === "backlog")
        await op("task.status", { id: task.num, status: "backlog" });
      return task;
    },
    onSuccess: (task) => {
      void client.invalidateQueries({ queryKey: opKey("task.list") });
      toast(`Angelegt · ${taskId(task.num)}${later ? " im Backlog" : ""}`, {
        description: task.title,
        action: { label: "Öffnen", onClick: () => openTask(task.num) },
      });
    },
  });

  const submit = async (stay: boolean) => {
    const final = effective;
    if ((!parsed.title && !audio) || create.isPending || recording) return;
    const tier = final.project
      ? projects.bySlug.get(final.project)?.tier
      : undefined;
    const optionList = answers.map((a) => a.trim()).filter(Boolean);
    if (withOptions && optionList.length === 1) {
      setError("Mindestens zwei Antwortoptionen, oder keine.");
      return;
    }
    try {
      await create.mutateAsync({
        audio,
        input: {
          title: parsed.title,
          body: body.trim() || undefined,
          assignee: final.assignee,
          project: final.project ?? undefined,
          side: tier === "produkt" ? (final.side ?? undefined) : undefined,
          weight: final.weight,
          priority: final.priority,
          status: later ? "backlog" : undefined,
          multiple:
            (withOptions && optionList.length >= 2 && multiple) || undefined,
          options:
            withOptions && optionList.length >= 2 ? optionList : undefined,
        },
      });
      setError(null);
      if (!stay) return onClose();
      setTitle("");
      setBody("");
      setAudio(null);
      upload.current = null;
      setAnswers(["", ""]);
      setWithOptions(false);
      setMultiple(false);
      titleRef.current?.focus();
    } catch (failure) {
      setError(errorText(failure));
    }
  };

  const listKeys = (
    event: KeyboardEvent,
    pick: (option: PickerOption) => void,
  ) => {
    if (!options.length) return false;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const delta = event.key === "ArrowDown" ? 1 : -1;
      setHighlight((highlight + delta + options.length) % options.length);
      return true;
    }
    if (event.key === "Enter" && !event.metaKey && !event.ctrlKey) {
      const option = options[highlight];
      if (option && !option.disabled) {
        event.preventDefault();
        pick(option);
        return true;
      }
    }
    return false;
  };

  const onTitleKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void submit(true);
      return;
    }
    if (token) {
      if (listKeys(event, acceptToken)) return;
      if (event.key === "Tab" && options[highlight]) {
        event.preventDefault();
        acceptToken(options[highlight]);
        return;
      }
    }
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void submit(false);
    }
  };

  const fieldDisplay: Record<TabField, ReactNode> = {
    assignee:
      effective.assignee === null
        ? "Pinnwand"
        : (() => {
            const who = actors.byHandle.get(effective.assignee ?? me.handle);
            return who ? (
              <span className="flex items-center gap-1.5">
                <Avatar actor={who} size="xs" className="-ml-1" />
                {who.handle === me.handle
                  ? "Ich"
                  : who.kind === "agent"
                    ? who.handle
                    : who.name}
              </span>
            ) : null;
          })(),
    project: effective.project ? (
      <span className="flex items-center gap-[7px]">
        <Bead hue={projects.hue(effective.project)} />
        {projects.bySlug.get(effective.project)?.name}
      </span>
    ) : null,
    side:
      product && effective.side ? (
        <span className="flex items-center gap-1.5">
          <MetalFill
            kind={effective.side === "sales" ? "rose" : "gunmetal"}
            className="size-2 rounded-full"
          />
          {sideLabel[effective.side]}
        </span>
      ) : null,
    weight: (
      <span className="flex items-center gap-1.5">
        <WeightGlyph weight={effective.weight} className="text-text-2" />
        {weightLabel[effective.weight]}
      </span>
    ),
    priority: (
      <span className="flex items-center gap-1.5">
        <IconFlag
          size={13}
          className={
            effective.priority === "high" ? "text-glut" : "text-text-2"
          }
        />
        {priorityLabel[effective.priority]}
      </span>
    ),
  };

  const ready = !recording && (parsed.title.length > 0 || audio !== null);

  const optionBox = "well mx-4 mt-2 rounded-[16px]";
  return (
    // Ctrl/⌘+Enter creates and stays open from any field; fields that handle
    // it themselves mark the event as handled.
    // biome-ignore lint/a11y/noStaticElementInteractions: a shortcut for the whole form, not a control
    <div
      className="flex min-h-0 flex-col"
      onKeyDown={(event) => {
        if (
          event.key === "Enter" &&
          (event.metaKey || event.ctrlKey) &&
          !event.defaultPrevented
        ) {
          event.preventDefault();
          void submit(true);
        }
      }}
    >
      <span
        aria-hidden="true"
        className="mx-auto mt-2.5 -mb-1 h-[5px] w-10 shrink-0 rounded-full bg-white/30 sm:hidden"
      />
      <div className="min-h-0 max-sm:overflow-y-auto max-sm:overscroll-contain">
        <div className="px-6 pt-5 max-sm:px-5">
          <Textarea
            ref={titleRef}
            bare
            autoFocus
            data-own-size
            aria-label="Titel der Aufgabe"
            role="combobox"
            aria-expanded={!!token}
            aria-controls={token ? listId : undefined}
            aria-activedescendant={
              token && options.length ? `${listId}-${highlight}` : undefined
            }
            aria-invalid={!!error}
            placeholder="Was steht an?"
            value={title}
            onChange={(event) => {
              setTitle(event.target.value);
              setCaret(event.target.selectionStart);
              setError(null);
            }}
            onSelect={(event) => setCaret(event.currentTarget.selectionStart)}
            onKeyDown={onTitleKey}
            onFocus={() => setActive(null)}
            className="text-[21px] leading-[27px] font-semibold tracking-[-0.015em] max-sm:text-[25px] max-sm:leading-[31px]"
          />
          {/* Right under the title, where the caret is: a long description
              below never pushes the suggestions out of sight, and nothing
              scrolls, so the caret line stays where it is. */}
          {token && (
            <div className="well -mx-2 mt-2 mb-1 rounded-[16px] max-sm:-mx-1">
              <OptionList
                id={listId}
                options={options}
                highlight={highlight}
                onPick={acceptToken}
              />
            </div>
          )}
          <Textarea
            bare
            aria-label="Beschreibung"
            placeholder="Details (optional)"
            value={body}
            onChange={(event) => setBody(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                event.preventDefault();
                void submit(true);
              }
            }}
            onFocus={() => setActive(null)}
            className="mt-1 max-h-40 overflow-y-auto text-body text-text-2"
          />
          <FieldMessage>{error}</FieldMessage>
        </div>

        <div className="flex flex-wrap items-center gap-1.5 px-6 pt-3.5 max-sm:px-5">
          {/* "Seite" (Sales or Produkt) exists only for a product. */}
          {primaryComposerFields
            .filter((field) => field !== "side" || product)
            .map((field) => {
              const focused = active === field;
              return (
                <div key={field} className="relative shrink-0">
                  <input
                    aria-label={fieldLabel[field]}
                    role="combobox"
                    aria-expanded={focused}
                    aria-controls={focused ? listId : undefined}
                    aria-activedescendant={
                      focused && options.length
                        ? `${listId}-${highlight}`
                        : undefined
                    }
                    value={focused ? query : ""}
                    onFocus={() => {
                      setActive(field);
                      setQuery("");
                    }}
                    onBlur={() =>
                      setActive((current) =>
                        current === field ? null : current,
                      )
                    }
                    onChange={(event) => setQuery(event.target.value)}
                    onKeyDown={(event) => {
                      if (
                        event.key === "Enter" &&
                        (event.metaKey || event.ctrlKey)
                      ) {
                        event.preventDefault();
                        void submit(true);
                        return;
                      }
                      const advance = () => {
                        const order = [...primaryComposerFields].filter(
                          (f) => f !== "side" || product,
                        );
                        const next = order[order.indexOf(field) + 1];
                        if (next)
                          document
                            .querySelector<HTMLInputElement>(
                              `[data-composer-field="${next}"]`,
                            )
                            ?.focus();
                        else titleRef.current?.focus();
                      };
                      if (
                        listKeys(event, (option) => {
                          pick(
                            field,
                            option.value === NONE ? null : option.value,
                          );
                          setQuery("");
                          advance();
                        })
                      )
                        return;
                      if (
                        event.key === "Backspace" &&
                        !query &&
                        field === "project"
                      ) {
                        pick("project", null);
                      }
                      if (event.key === "Escape" && query) {
                        event.stopPropagation();
                        setQuery("");
                      }
                    }}
                    data-composer-field={field}
                    placeholder={focused ? "Suchen …" : undefined}
                    className={cx(
                      "peer h-[30px] rounded-full px-3 text-meta outline-none pointer-coarse:h-[38px]",
                      focused
                        ? "w-40 bg-strom/18 text-text shadow-[inset_0_0_0_1.5px_rgb(111_157_255/0.7)] placeholder:text-text-2"
                        : "absolute inset-0 w-full cursor-pointer text-transparent caret-transparent opacity-0",
                    )}
                  />
                  {!focused && (
                    <span
                      aria-hidden="true"
                      className={cx(
                        "pointer-events-none flex h-[30px] items-center gap-1.5 rounded-full bg-fill-1 px-3 text-meta font-medium whitespace-nowrap shadow-[inset_0_0_0_1px_var(--color-line),inset_0_1px_0_rgb(255_255_255/0.08)] transition-colors duration-150 peer-hover:bg-fill-3 pointer-coarse:h-[38px] pointer-coarse:px-4 pointer-coarse:text-body",
                        fieldDisplay[field] ? "text-text" : "text-text-2",
                      )}
                    >
                      {fieldDisplay[field] ?? fieldLabel[field]}
                    </span>
                  )}
                </div>
              );
            })}
          <button
            type="button"
            onClick={() => setWithOptions(!withOptions)}
            aria-pressed={withOptions}
            className={cx(
              "press flex h-[30px] shrink-0 items-center gap-1 rounded-full px-2.5 text-meta font-medium whitespace-nowrap outline-none focus-visible:outline-solid pointer-coarse:h-[38px]",
              withOptions ? "text-text" : "text-text-2 hover-fine:text-text",
            )}
          >
            <IconPlus size={12} />
            Antwortoptionen
          </button>
          <Tooltip
            content={`Statt nach Heute in den Backlog. ${terms.backlog}`}
          >
            <button
              type="button"
              onClick={() => setLater(!later)}
              aria-pressed={later}
              className={cx(
                "press flex h-[30px] shrink-0 items-center gap-1.5 rounded-full px-2.5 text-meta font-medium whitespace-nowrap outline-none focus-visible:outline-solid pointer-coarse:h-[38px]",
                later
                  ? "bg-fill-2 text-text shadow-[inset_0_0_0_1px_var(--color-line)]"
                  : "text-text-2 hover-fine:text-text",
              )}
            >
              <IconBacklog size={13} />
              Für später
            </button>
          </Tooltip>
        </div>

        {active && (
          <div key={active} ref={reveal} className={optionBox}>
            <OptionList
              id={listId}
              options={options}
              highlight={highlight}
              current={
                active === "assignee"
                  ? effective.assignee === null
                    ? NONE
                    : (effective.assignee ?? me.handle)
                  : (effective[active] ?? NONE)
              }
              onPick={(option) => {
                pick(active, option.value === NONE ? null : option.value);
                setQuery("");
                // A pick closes the picker, so the next click lands where it
                // points instead of only closing the list.
                setActive(null);
              }}
            />
          </div>
        )}

        {withOptions && (
          <div className="grid gap-1.5 px-6 pt-3 max-sm:px-5 sm:grid-cols-2">
            <label className="sm:col-span-2">
              <input
                type="checkbox"
                checked={multiple}
                onChange={(event) => setMultiple(event.target.checked)}
              />{" "}
              Mehrfachauswahl
            </label>
            {answers.map((answer, index) => (
              <input
                // biome-ignore lint/suspicious/noArrayIndexKey: fixed answer slots
                key={index}
                aria-label={`Option ${index + 1}`}
                placeholder={`Option ${index + 1}`}
                maxLength={120}
                value={answer}
                onChange={(event) => {
                  const next = [...answers];
                  next[index] = event.target.value;
                  if (
                    index === next.length - 1 &&
                    next.length < 4 &&
                    event.target.value
                  )
                    next.push("");
                  setAnswers(next);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Enter") {
                    event.preventDefault();
                    void submit(event.metaKey || event.ctrlKey);
                  }
                }}
                className={cx(fieldStyle, "h-10 rounded-[12px]")}
              />
            ))}
          </div>
        )}
      </div>

      <div className="flex shrink-0 items-center gap-3 px-6 pt-4 pb-5 max-sm:flex-wrap max-sm:px-5 max-sm:pt-6 max-sm:pb-[max(20px,var(--safe-bottom))]">
        <VoiceRecorder
          key={incomingAudio.revision}
          file={audio}
          onFile={setAudio}
          onActive={setRecording}
          busy={create.isPending}
        />
        <span className="ml-auto hidden shrink-0 items-center gap-1.5 text-[12.5px] text-text-3 lg:flex">
          <Kbd keys={["Tab"]} /> Felder
          <span
            className="ml-2 font-mono text-text-2"
            title="Im Titel: @ Person, # Projekt, ! Prio (!hoch), / Seite (/sales)"
          >
            @ # ! /
          </span>{" "}
          Kürzel
          <Kbd keys={[mac ? "⌘" : "Ctrl", "↵"]} className="ml-2" /> und weiter
        </span>
        <Button
          variant="primary"
          size={phone ? "lg" : "md"}
          className="shrink-0 max-lg:ml-auto"
          disabled={!ready || create.isPending}
          onClick={() => void submit(false)}
        >
          {audio ? "Speichern" : "Anlegen"}
          <Kbd
            keys={["↵"]}
            className={cx("-mr-1.5 max-sm:hidden", kbdOnChrome)}
          />
        </Button>
      </div>
    </div>
  );
}
