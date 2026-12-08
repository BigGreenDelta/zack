import { keepPreviousData, useQuery } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import {
  type KeyboardEvent,
  type Ref,
  useDeferredValue,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import { errorText, op, opQuery } from "../lib/api";
import { useMe, useProjects } from "../shell/data";
import { Bead } from "../ui/Bead";
import { cx } from "../ui/cx";
import { IconClock, IconPlay, IconPlus } from "../ui/icons";
import { toast } from "../ui/Toast";
import { useTimeWrite } from "./actions";
import { type Entry, entryLabel } from "./model";
import { useTimer } from "./Timer";

type Parsed = OpOutput<"time.parse">;
export type LineHandle = { fill: (text: string) => void; focus: () => void };

/** Distinct recent work, newest first: what one click should start again. */
export function useRecents(limit = 6) {
  const me = useMe();
  const timer = useTimer();
  const list = useQuery(opQuery("time.list", { actor: me.handle, limit: 120 }))
    .data?.entries;
  const seen = new Set<string>();
  const recents: Entry[] = [];
  for (const entry of list ?? []) {
    const key = `${entry.project?.slug}:${entry.task?.num}:${entry.description.trim().toLowerCase()}`;
    if (seen.has(key) || !entry.endedAt) continue;
    seen.add(key);
    const running = timer?.entry;
    if (
      running &&
      running.project?.slug === entry.project?.slug &&
      running.task?.num === entry.task?.num &&
      running.description === entry.description
    )
      continue;
    recents.push(entry);
    if (recents.length === limit) break;
  }
  return recents;
}

/**
 * Die Zeile: type what you are doing or what happened, in plain German, and
 * press Enter. The server reads it (`time.parse`); the line shows what Enter
 * will do before it does it.
 */
export function TimeLine({
  day,
  autoFocus,
  onDone,
  placeholder = "Woran arbeitest du?",
  handle,
  recents = true,
  large = false,
}: {
  day?: string;
  autoFocus?: boolean;
  onDone?: () => void;
  placeholder?: string;
  handle?: Ref<LineHandle>;
  recents?: boolean;
  large?: boolean;
}) {
  const timer = useTimer();
  const projects = useProjects();
  const { write, busy } = useTimeWrite();
  const input = useRef<HTMLInputElement>(null);
  const chips = useRef<HTMLDivElement>(null);
  const [text, setText] = useState("");
  const [message, setMessage] = useState("");
  const recent = useRecents();
  const wanted = useDeferredValue(text.trim());
  const query = useQuery({
    ...opQuery("time.parse", { text: wanted, day }),
    enabled: wanted.length > 1,
    placeholderData: keepPreviousData,
    staleTime: 15000,
  });
  const preview = wanted.length > 1 && text.trim() ? query.data : undefined;
  useImperativeHandle(handle, () => ({
    fill(next) {
      setText(next);
      setMessage("");
      requestAnimationFrame(() => {
        const field = input.current;
        field?.focus();
        field?.setSelectionRange(next.length, next.length);
      });
    },
    focus: () => input.current?.focus(),
  }));

  async function commit() {
    const phrase = text.trim();
    if (!phrase || busy || timer?.busy) return;
    setMessage("");
    try {
      const parsed: Parsed =
        preview && wanted === phrase
          ? preview
          : await op("time.parse", { text: phrase, day });
      if (parsed.timer) await timer?.startInput(parsed.timer);
      else if (parsed.entry)
        await write("time.add", parsed.entry, "Zeit erfasst");
      else return setMessage(parsed.summary);
      setText("");
      onDone?.();
    } catch (error) {
      setMessage(errorText(error));
    }
  }
  function keys(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key === "Enter") {
      event.preventDefault();
      void commit();
    } else if (event.key === "Escape" && text) {
      event.stopPropagation();
      setText("");
      setMessage("");
    } else if (event.key === "ArrowDown" && !text) {
      event.preventDefault();
      chips.current?.querySelector<HTMLButtonElement>("button")?.focus();
    }
  }
  function chipKeys(event: KeyboardEvent<HTMLDivElement>) {
    const buttons = [
      ...(chips.current?.querySelectorAll<HTMLButtonElement>("button") ?? []),
    ];
    const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (index < 0) return;
    const step =
      event.key === "ArrowRight" || event.key === "ArrowDown"
        ? 1
        : event.key === "ArrowLeft"
          ? -1
          : 0;
    if (event.key === "ArrowUp") {
      event.preventDefault();
      input.current?.focus();
    } else if (step) {
      event.preventDefault();
      event.stopPropagation();
      buttons[Math.min(buttons.length - 1, Math.max(0, index + step))]?.focus();
    }
  }
  const icon = !preview ? (
    <IconClock size={large ? 19 : 17} />
  ) : preview.action === "start" ? (
    <IconPlay size={large ? 18 : 16} />
  ) : preview.action === "add" ? (
    <IconPlus size={large ? 19 : 17} />
  ) : (
    <IconClock size={large ? 19 : 17} />
  );
  return (
    <div className="min-w-0">
      <label
        className={cx(
          "well flex items-center gap-3 rounded-card px-4 text-text-2 focus-within:text-strom",
          large ? "min-h-14" : "min-h-12",
        )}
      >
        <span aria-hidden className="shrink-0">
          {icon}
        </span>
        <input
          ref={input}
          // biome-ignore lint/a11y/noAutofocus: the line is the page's purpose.
          autoFocus={autoFocus}
          value={text}
          onChange={(event) => {
            setText(event.target.value);
            setMessage("");
          }}
          onKeyDown={keys}
          aria-label="Zeit erfassen"
          aria-describedby="time-line-preview"
          placeholder={placeholder}
          maxLength={300}
          enterKeyHint="done"
          autoComplete="off"
          className={cx(
            "min-w-0 flex-1 bg-transparent text-text outline-none placeholder:text-text-3",
            large ? "text-lede" : "text-body",
          )}
        />
      </label>
      <p
        id="time-line-preview"
        aria-live="polite"
        className={cx(
          "min-h-6 truncate px-4 pt-1.5 text-meta",
          message || preview?.action === null
            ? "text-bernstein"
            : "text-text-2",
        )}
      >
        {message ||
          (text.trim() && preview?.summary) ||
          (text.trim()
            ? ""
            : "Zum Beispiel: 2h gestern Angebot · 9 bis 11 Daily")}
      </p>
      {recents && recent.length > 0 && (
        <div
          ref={chips}
          role="toolbar"
          aria-label="Zuletzt"
          onKeyDown={chipKeys}
          className="no-scrollbar mt-1 flex gap-1.5 max-sm:-mx-4 max-sm:overflow-x-auto max-sm:px-4 max-sm:pb-1 sm:flex-wrap"
        >
          {recent.map((entry) => (
            <button
              key={entry.id}
              type="button"
              disabled={timer?.busy}
              title={`${entryLabel(entry)} · ${entry.project?.name ?? "Ohne Projekt"}`}
              onClick={() => {
                if (!timer) return;
                void timer
                  .startInput({ from: entry.id })
                  .then(onDone)
                  .catch((error) => toast.error(errorText(error)));
              }}
              className="press inline-flex h-9 max-w-[240px] shrink-0 items-center gap-2 rounded-full bg-fill-1 px-3 text-meta text-text-2 ring-1 ring-line ring-inset hover-fine:bg-fill-2 hover-fine:text-text focus-visible:text-text pointer-coarse:h-10"
            >
              <Bead
                hue={
                  entry.project ? projects.hue(entry.project.slug) : undefined
                }
              />
              <span className="truncate">{entryLabel(entry)}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
