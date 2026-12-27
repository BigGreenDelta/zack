import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { fieldLimits } from "@zack/core/text-limits";
import {
  type FormEvent,
  Fragment,
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useLanguage } from "../i18n";
import { useOpenTask } from "../shell/shell-state";
import { useTaskKeyLookup } from "../tasks/key-index";
import { taskAddress } from "../tasks/task-link";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconArrowUp, IconClose, IconComment } from "../ui/icons";
import { toast } from "../ui/Toast";
import {
  type Actor,
  channelsQuery,
  loadThread,
  type Message,
  markRead,
  parseRelayResponse,
  type Thread,
} from "./relay";

/**
 * A thread of messages, as `zack chat` keeps it: one sheet of glass at the
 * right edge, opened by a notification through `#chat=<channel>`
 * (`MessageLink`). Everything runs over the relay (`/api/v1/relay/*`): the
 * same channels an agent reaches from any machine.
 */

/** A message on its way: shown in the thread before the relay confirms it. */
type Pending = { key: string; channel: string; body: string; at: number };

const copy = {
  de: {
    title: "Nachrichten",
    close: "Nachrichten schließen",
    empty: "Noch keine Nachrichten. Schreib die erste.",
    placeholder: (to: string) => `Nachricht an ${to}`,
    send: "Senden",
    sending: "wird gesendet",
    listening: "hört zu",
    failed: "Nicht gesendet. Prüf die Verbindung.",
    loadFailed: "Nachrichten nicht geladen.",
    retry: "Erneut versuchen",
    private: "Nur ihr zwei seht das.",
  },
  en: {
    title: "Messages",
    close: "Close messages",
    empty: "No messages yet. Write the first one.",
    placeholder: (to: string) => `Message ${to}`,
    send: "Send",
    sending: "sending",
    listening: "listening",
    failed: "Not sent. Check the connection.",
    loadFailed: "Messages didn't load.",
    retry: "Try again",
    private: "Only the two of you see this.",
  },
} as const;

/** Messages closer than this from the same sender read as one burst. */
const BURST_MS = 5 * 60_000;

async function fetchRelayMessages(
  channel: string,
  before?: string,
): Promise<Thread> {
  const response = await fetch("/api/v1/relay/messages", {
    method: "POST",
    headers: {
      accept: "application/json",
      "content-type": "application/json",
    },
    body: JSON.stringify({
      ...(channel.startsWith("@") ? { with: channel } : { channel }),
      ...(before && { before, limit: 200 }),
    }),
  });
  return parseRelayResponse<Thread>(response);
}

/** A message's row in the thread. */
const rowOf = (list: HTMLElement, id: string) =>
  list.querySelector<HTMLElement>(`[data-message="${id}"]`);

const atEnd = (list: HTMLElement) =>
  list.scrollHeight - list.scrollTop - list.clientHeight < 48;

/** `dm:…` reads as the other person; task and project channels as Z-12 and #slug. */
function label(
  channel: string,
  partner: Actor | null | undefined,
  keyFor: (num: number) => string,
) {
  if (channel.startsWith("dm:")) return partner ? `@${partner.handle}` : "@";
  return channel
    .replace(/^task:(\d+)$/, (_, num) => keyFor(Number(num)))
    .replace(/^project:/, "#")
    .replace(/^room:/, "# ");
}

function time(iso: string, language: string) {
  return new Date(iso).toLocaleTimeString(language, {
    hour: "2-digit",
    minute: "2-digit",
  });
}

const dayKey = (iso: string) => new Date(iso).toDateString();

/** "Heute", "Gestern", else a short weekday and date. */
function dayLabel(iso: string, language: string) {
  const date = new Date(iso);
  const start = (d: Date) =>
    new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((start(date) - start(new Date())) / 86_400_000);
  if (days === 0 || days === -1) {
    const word = new Intl.RelativeTimeFormat(language, {
      numeric: "auto",
    }).format(days, "day");
    return word.charAt(0).toLocaleUpperCase(language) + word.slice(1);
  }
  return date.toLocaleDateString(language, {
    weekday: "short",
    day: "numeric",
    month: "short",
  });
}

/** Z-12 in a message is a small pill that opens the task. */
function Body({ text }: { text: string }) {
  const openTask = useOpenTask();
  const navigate = useNavigate();
  const keyFor = useTaskKeyLookup(/\bZ-\d/i.test(text));
  const parts: ReactNode[] = [];
  let last = 0;
  for (const match of text.matchAll(
    /\b(?:Z|[A-Z][A-Z0-9]{1,9})-\d{1,10}\b/gi,
  )) {
    const at = match.index ?? 0;
    if (at > last) parts.push(text.slice(last, at));
    const num = taskAddress(match[0]);
    if (!num) {
      parts.push(match[0]);
      last = at + match[0].length;
      continue;
    }
    parts.push(
      <button
        key={`${at}-${num}`}
        type="button"
        onClick={() =>
          typeof num === "number"
            ? openTask(num)
            : void navigate({ to: "/alle/$ref", params: { ref: num } })
        }
        className="press mx-px inline-flex h-[1.45em] items-center rounded-full bg-strom/14 px-1.5 align-[0.06em] font-mono text-[0.86em] font-medium text-strom-ink shadow-[inset_0_0_0_1px_color-mix(in_oklab,var(--color-strom)_32%,transparent)] outline-none transition-[background-color,transform] duration-150 ease-out hover-fine:bg-strom/24 focus-visible:outline-solid"
      >
        {typeof num === "number" ? keyFor(num) : match[0]}
      </button>,
    );
    last = at + match[0].length;
  }
  if (last < text.length) parts.push(text.slice(last));
  return (
    <p className="text-body whitespace-pre-wrap text-text wrap-anywhere">
      {parts}
    </p>
  );
}

/**
 * A draft typed under `@handle` while the DM resolved moves to the DM's
 * canonical name. When that conversation already had words, both stay:
 * the earlier draft first, the new words below it.
 */
export function moveDraft(
  drafts: Record<string, string>,
  from: string,
  to: string,
): Record<string, string> {
  if (from === to) return drafts;
  const moving = drafts[from];
  if (!moving) return drafts;
  const { [from]: _moved, ...rest } = drafts;
  const there = drafts[to];
  return { ...rest, [to]: there ? `${there}\n\n${moving}` : moving };
}

export function Drawer({
  channel,
  close,
}: {
  channel: string;
  close: () => void;
}) {
  const language = useLanguage() === "de" ? "de" : "en";
  const t = copy[language];
  const queries = useQueryClient();
  // Closing gives the keyboard back to where it was, e.g. the rail's icon.
  const keyFor = useTaskKeyLookup(channel.startsWith("task:"));
  const [before] = useState(() => document.activeElement);
  useEffect(
    () => () => {
      if (before instanceof HTMLElement) before.focus({ preventScroll: true });
    },
    [before],
  );
  const directory = useQuery(channelsQuery);
  const thread = useQuery({
    queryKey: ["relay", "messages", channel],
    queryFn: () =>
      loadThread(
        queries.getQueryData<Thread>(["relay", "messages", channel]),
        (before) => fetchRelayMessages(channel, before),
      ),
    // The stream only runs while the chat is open: what came in meanwhile is
    // fetched on every opening.
    staleTime: 0,
  });
  // A DM opened by handle (@jp) settles on its canonical name (dm:…).
  const current = thread.data?.channel ?? channel;
  const me = directory.data?.me;
  const actors = directory.data?.actors ?? [];
  const byId = useMemo(() => new Map(actors.map((a) => [a.id, a])), [actors]);
  const partnerOf = (name: string) => {
    const ids = /^dm:([^:]+):([^:]+)$/.exec(name);
    if (!ids) return null;
    return byId.get(ids[1] === me ? ids[2] : ids[1]) ?? null;
  };
  const partner = channel.startsWith("@")
    ? actors.find((a) => `@${a.handle}` === channel)
    : partnerOf(current);

  // The live tunnel: one SSE connection while the drawer is open.
  useEffect(() => {
    const stream = new EventSource("/api/v1/relay/stream");
    let timer: ReturnType<typeof setTimeout> | undefined;
    stream.addEventListener("message", (event) => {
      const message = JSON.parse(event.data) as Message;
      queries.setQueryData<Thread>(
        ["relay", "messages", channel],
        (previous) =>
          previous &&
          previous.channel === message.channel &&
          !previous.messages.some((m) => m.id === message.id)
            ? {
                ...previous,
                messages: [...previous.messages, message],
                // Read at once if it comes into view, before a count flashes
                // up; the server knows whether it was for me.
                unread: [...(previous.unread ?? []), message.id],
              }
            : previous,
      );
      timer ??= setTimeout(() => {
        timer = undefined;
        void queries.invalidateQueries({ queryKey: ["relay", "channels"] });
      }, 300);
    });
    return () => {
      stream.close();
      if (timer) clearTimeout(timer);
    };
  }, [channel, queries]);

  // Words on their way, per conversation, until the relay confirms them.
  const [pending, setPending] = useState<Pending[]>([]);
  const messages = thread.data?.messages ?? [];
  const waiting = pending.filter(
    (p) =>
      (p.channel === channel || p.channel === current) &&
      // The stream can deliver the message before the send call returns.
      !messages.some(
        (m) =>
          m.sender.id === me &&
          m.body === p.body &&
          Date.parse(m.createdAt) >= p.at - 30_000,
      ),
  );

  const list = useRef<HTMLDivElement>(null);
  const settled = useRef(true);
  const count = messages.length + waiting.length;
  const fresh = thread.isFetchedAfterMount;
  const landed = useRef<string | null>(null);

  // Read is what was in view, to its last line, in a tab someone looks at.
  const reported = useRef(new Set<string>());
  const outbox = useRef<string[]>([]);
  const sending = useRef(false);
  const look = useRef(() => {});
  look.current = () => {
    const element = list.current;
    // Before it has landed, the thread may show a copy from an earlier visit.
    if (!element || landed.current !== current) return;
    if (document.visibilityState !== "visible") return;
    const { top, bottom } = element.getBoundingClientRect();
    for (const id of thread.data?.unread ?? []) {
      if (reported.current.has(id)) continue;
      const end = rowOf(element, id)?.getBoundingClientRect().bottom;
      if (end === undefined || end <= top || end > bottom + 1) continue;
      reported.current.add(id);
      outbox.current.push(id);
    }
    void report();
  };
  /** One request at a time; what comes into view meanwhile goes together. */
  async function report() {
    if (sending.current) return;
    sending.current = true;
    while (outbox.current.length) {
      const ids = outbox.current.splice(0, 200);
      if (!(await markRead(queries, ids)))
        for (const id of ids) reported.current.delete(id);
    }
    sending.current = false;
  }
  useEffect(() => {
    const read = () => look.current();
    document.addEventListener("visibilitychange", read);
    window.addEventListener("resize", read);
    return () => {
      document.removeEventListener("visibilitychange", read);
      window.removeEventListener("resize", read);
    };
  }, []);

  // Follow the conversation while the reader is at its end; someone who
  // scrolled up to read stays where they are. A newly opened thread lands
  // at its first unread message, else at its end.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new thread starts at its end
  useLayoutEffect(() => {
    settled.current = true;
  }, [current]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: scroll when the thread or its length changes
  useLayoutEffect(() => {
    const element = list.current;
    if (!element) return;
    if (settled.current) element.scrollTop = element.scrollHeight;
    if (fresh && landed.current !== current) {
      landed.current = current;
      const unread = new Set(thread.data?.unread);
      const first = messages.find((m) => unread.has(m.id));
      const row = first && rowOf(element, first.id);
      if (row)
        element.scrollTop +=
          row.getBoundingClientRect().top -
          element.getBoundingClientRect().top -
          48;
      settled.current = atEnd(element);
    }
    look.current();
  }, [count, current, fresh, thread.data]);

  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [close]);

  return (
    <>
      {/* On a phone the thread is a sheet over a dimmed page; on a wide
          screen a panel over a lightly dimmed one, so its edge never cuts
          through the rows behind it. A click outside closes it. */}
      <button
        type="button"
        aria-label={t.close}
        tabIndex={-1}
        onClick={close}
        className="chat-scrim fixed inset-0 z-30 bg-scrim/55 drawer-in [--drawer-from:none] md:bg-scrim/45"
      />
      <aside
        aria-label={t.title}
        className="phone-sheet rim fixed z-30 flex overflow-hidden bg-raised drawer-in max-md:inset-x-0 max-md:top-[calc(var(--safe-top,0px)+10px)] max-md:bottom-[var(--keyboard,0px)] max-md:rounded-t-[30px] md:inset-y-0 md:right-0 md:w-[min(520px,100vw)] md:rounded-l-window"
      >
        <section className="flex min-w-0 flex-1 flex-col">
          <header className="flex min-h-[60px] shrink-0 items-center gap-3 border-b border-line pr-3 pl-4">
            {/* A room already reads "# team": only a person or a task
                needs a mark of its own. */}
            {partner ? (
              <Avatar actor={partner} size="sm" />
            ) : (
              current.startsWith("task:") && (
                <span
                  aria-hidden="true"
                  className="glass-chip grid size-[26px] shrink-0 place-items-center rounded-[9px] font-mono text-[13px] text-text-2"
                >
                  Z
                </span>
              )
            )}
            <div className="min-w-0">
              <h2
                className={cx(
                  "truncate text-title font-semibold text-text",
                  partner?.kind === "agent" && "font-mono",
                )}
              >
                {partner
                  ? partner.kind === "agent"
                    ? `@${partner.handle}`
                    : partner.name
                  : label(current, null, keyFor)}
              </h2>
              {partner && (
                <p className="flex items-center gap-1.5 text-meta text-text-3">
                  {partner.kind === "agent" && partner.listening && (
                    <>
                      <span
                        aria-hidden="true"
                        className="live-dot [--dot:6px]"
                      />
                      <span className="text-text-2">{t.listening}</span>
                      <span aria-hidden="true">·</span>
                    </>
                  )}
                  <span className="truncate">{t.private}</span>
                </p>
              )}
            </div>
            <Button
              variant="ghost"
              size="sm"
              square
              aria-label={t.close}
              onClick={close}
              className="ml-auto max-md:size-11"
            >
              <IconClose size={16} />
            </Button>
          </header>

          <div
            ref={list}
            onScroll={(event) => {
              settled.current = atEnd(event.currentTarget);
              look.current();
            }}
            aria-live="polite"
            aria-relevant="additions"
            className="scroll-fade flex min-h-0 flex-1 flex-col overflow-y-auto overscroll-contain px-4 py-4"
          >
            {thread.isPending && <ThreadSkeleton />}
            {thread.isError && !thread.data && (
              <div className="m-auto flex flex-col items-center gap-3 text-center">
                <p className="text-body text-text-2">{t.loadFailed}</p>
                <Button
                  size="sm"
                  variant="secondary"
                  onClick={() => void thread.refetch()}
                >
                  {t.retry}
                </Button>
              </div>
            )}
            {thread.data && !messages.length && !waiting.length && (
              <div className="m-auto flex max-w-60 flex-col items-center gap-3 text-center">
                <span className="glass-chip grid size-11 place-items-center rounded-full text-text-2">
                  <IconComment size={20} />
                </span>
                <p className="text-body text-pretty text-text-2">{t.empty}</p>
              </div>
            )}
            {messages.map((message, index) => {
              const previous = messages[index - 1];
              const next = messages[index + 1];
              const newDay =
                !previous ||
                dayKey(previous.createdAt) !== dayKey(message.createdAt);
              return (
                <Fragment key={message.id}>
                  {newDay && (
                    <DayDivider iso={message.createdAt} language={language} />
                  )}
                  <MessageRow
                    message={message}
                    mine={message.sender.id === me}
                    language={language}
                    joinTop={!newDay && sameBurst(previous, message)}
                    joinBottom={
                      !!next &&
                      dayKey(next.createdAt) === dayKey(message.createdAt) &&
                      sameBurst(message, next)
                    }
                  />
                </Fragment>
              );
            })}
            {waiting.map((p) => (
              <PendingRow key={p.key} body={p.body} label={t.sending} />
            ))}
          </div>

          <Composer
            requestedChannel={channel}
            channel={current}
            placeholder={t.placeholder(
              partner ? `@${partner.handle}` : label(current, null, keyFor),
            )}
            sendLabel={t.send}
            failed={t.failed}
            onPending={(body, target) => {
              const key = `${Date.now()}-${Math.random()}`;
              settled.current = true;
              setPending((previous) => [
                ...previous,
                { key, channel: target, body, at: Date.now() },
              ]);
              return key;
            }}
            onSettled={(key) =>
              setPending((previous) => previous.filter((p) => p.key !== key))
            }
            onSent={(message) => {
              queries.setQueryData<Thread>(
                ["relay", "messages", channel],
                (previous) =>
                  previous &&
                  !previous.messages.some((m) => m.id === message.id)
                    ? { ...previous, messages: [...previous.messages, message] }
                    : previous,
              );
              void queries.invalidateQueries({
                queryKey: ["relay", "channels"],
              });
            }}
          />
        </section>
      </aside>
    </>
  );
}

const sameBurst = (a: Message | undefined, b: Message) =>
  !!a &&
  a.sender.id === b.sender.id &&
  Date.parse(b.createdAt) - Date.parse(a.createdAt) < BURST_MS;

function DayDivider({ iso, language }: { iso: string; language: string }) {
  return (
    <div className="my-3 flex items-center gap-3 text-eyebrow font-medium text-text-3 first:mt-0">
      <span aria-hidden="true" className="h-px flex-1 bg-line" />
      {dayLabel(iso, language)}
      <span aria-hidden="true" className="h-px flex-1 bg-line" />
    </div>
  );
}

function ThreadSkeleton() {
  return (
    <div aria-hidden="true" className="mt-auto flex flex-col gap-3">
      {[64, 48, 72].map((width, index) => (
        <div
          key={width}
          className={cx("flex gap-2.5", index === 1 && "flex-row-reverse")}
        >
          <span className="size-[26px] shrink-0 rounded-full bg-fill-2" />
          <span
            className="h-12 rounded-[16px] bg-fill-1 motion-safe:animate-pulse"
            style={{ width: `${width}%` }}
          />
        </div>
      ))}
    </div>
  );
}

/**
 * One message. A burst from the same sender shows the avatar and name once;
 * the bubbles inside it tuck their inner corners together, iMessage-like.
 */
function MessageRow({
  message,
  mine,
  language,
  joinTop,
  joinBottom,
}: {
  message: Message;
  mine: boolean;
  language: string;
  joinTop: boolean;
  joinBottom: boolean;
}) {
  const agent = message.sender.kind === "agent";
  return (
    <div
      data-message={message.id}
      className={cx(
        "group/msg flex items-end gap-2.5",
        mine && "flex-row-reverse",
        joinTop ? "mt-0.5" : "mt-3 first:mt-0",
      )}
    >
      {joinBottom ? (
        <span aria-hidden="true" className="w-[26px] shrink-0" />
      ) : (
        <Avatar actor={message.sender} size="sm" me={mine} />
      )}
      <div
        className={cx(
          "relative flex max-w-[78%] min-w-0 flex-col gap-0.5 rounded-[18px] px-3 py-2",
          mine ? "bg-fill-2" : "glass-chip",
          // An agent's words look like an agent's, never like a person's.
          agent && "shadow-[inset_0_0_0_1px_var(--color-line)]",
          joinTop && (mine ? "rounded-tr-[6px]" : "rounded-tl-[6px]"),
          joinBottom && (mine ? "rounded-br-[6px]" : "rounded-bl-[6px]"),
        )}
      >
        {!joinTop && (
          <span className="flex items-baseline gap-2 text-meta text-text-3">
            <span
              className={cx(
                "truncate font-semibold text-text-2",
                agent && "font-mono font-medium",
              )}
            >
              {agent ? `@${message.sender.handle}` : message.sender.name}
            </span>
            <time
              dateTime={message.createdAt}
              className="shrink-0 tabular-nums"
            >
              {time(message.createdAt, language)}
            </time>
          </span>
        )}
        <Body text={message.body} />
      </div>
      {joinTop && (
        <time
          dateTime={message.createdAt}
          className="mb-2 shrink-0 text-[11px] text-text-3 tabular-nums opacity-0 transition-opacity duration-150 group-hover/msg:opacity-100 pointer-coarse:hidden"
        >
          {time(message.createdAt, language)}
        </time>
      )}
    </div>
  );
}

/** My message before the relay has it: the same bubble, quieter. */
function PendingRow({ body, label }: { body: string; label: string }) {
  return (
    <div className="mt-1.5 flex flex-row-reverse items-end gap-2.5">
      <span aria-hidden="true" className="w-[26px] shrink-0" />
      <div className="flex max-w-[78%] min-w-0 flex-col items-end gap-1">
        <div className="rounded-[18px] rounded-br-[6px] bg-fill-2 px-3 py-2 opacity-60">
          <p className="text-body whitespace-pre-wrap text-text wrap-anywhere">
            {body}
          </p>
        </div>
        <span className="text-[11px] text-text-3">{label}…</span>
      </div>
    </div>
  );
}

function Composer({
  requestedChannel,
  channel,
  placeholder,
  sendLabel,
  failed,
  onPending,
  onSettled,
  onSent,
}: {
  requestedChannel: string;
  channel: string;
  placeholder: string;
  sendLabel: string;
  failed: string;
  /** Show the words in the thread now; returns a key for `onSettled`. */
  onPending: (body: string, channel: string) => string;
  onSettled: (key: string) => void;
  onSent: (message: Message) => void;
}) {
  // One draft per conversation: what was typed in a DM stays with that DM
  // when the reader switches to a room, and can only ever be sent there.
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  // Move a draft typed while @handle was resolving before painting the DM.
  useLayoutEffect(() => {
    if (requestedChannel === channel) return;
    setDrafts((previous) => moveDraft(previous, requestedChannel, channel));
  }, [requestedChannel, channel]);
  // Where the reader is right now, for a send that fails after a switch.
  const where = useRef({ requestedChannel, channel });
  where.current = { requestedChannel, channel };

  const text = drafts[channel] ?? "";
  const setText = (value: string) =>
    setDrafts((previous) => ({ ...previous, [channel]: value }));
  const [busy, setBusy] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (channel) field.current?.focus();
  }, [channel]);

  async function submit(event?: FormEvent) {
    event?.preventDefault();
    // Captured now: switching conversations mid-send changes neither.
    const target = channel;
    const draft = drafts[target] ?? "";
    const body = draft.trim();
    if (!body || busy) return;
    setBusy(true);
    // Optimistic: the words leave the field at once and wait in the
    // thread. Clear only the sent draft, and keep it if it was edited.
    setDrafts((previous) => {
      if (previous[target] !== draft) return previous;
      const { [target]: _sent, ...rest } = previous;
      return rest;
    });
    const key = onPending(body, target);
    try {
      const response = await fetch("/api/v1/relay/send", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          ...(target.startsWith("@") ? { to: target } : { channel: target }),
          body,
          metadata: { harness: "web" },
        }),
      });
      const result = await response.json().catch(() => null);
      if (!result?.ok) throw new Error(result?.error?.message ?? failed);
      onSent(result.data as Message);
    } catch (error) {
      // Give the words back to the conversation they were written in. A
      // DM opened by @handle may have settled on its dm:… name meanwhile;
      // anything typed since stays, below the returned draft.
      const now = where.current;
      const home =
        target === now.requestedChannel && now.channel !== target
          ? now.channel
          : target;
      setDrafts((previous) => ({
        ...previous,
        [home]: previous[home] ? `${draft}\n${previous[home]}` : draft,
      }));
      toast(error instanceof Error ? error.message : failed);
    } finally {
      onSettled(key);
      setBusy(false);
      field.current?.focus();
    }
  }

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (
      event.key === "Enter" &&
      !event.shiftKey &&
      !event.nativeEvent.isComposing
    ) {
      event.preventDefault();
      void submit();
    }
  }

  return (
    <form
      onSubmit={submit}
      className="flex shrink-0 items-end gap-2 border-t border-line p-3 max-md:pb-[max(12px,var(--safe-bottom))]"
    >
      <textarea
        ref={field}
        rows={1}
        value={text}
        maxLength={fieldLimits.relayBody}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={onKeyDown}
        placeholder={placeholder}
        aria-label={placeholder}
        enterKeyHint="send"
        className="well max-h-40 min-h-11 flex-1 resize-none rounded-[22px] px-4 py-2.5 text-body text-text outline-none transition-[background-color] duration-150 [field-sizing:content] placeholder:text-text-3 focus:bg-well-focus focus-visible:outline-solid max-md:text-[16px]"
      />
      <Button
        type="submit"
        variant="primary"
        square
        aria-label={sendLabel}
        disabled={busy || !text.trim()}
        className="size-11 rounded-full"
      >
        <IconArrowUp size={18} />
      </Button>
    </form>
  );
}
