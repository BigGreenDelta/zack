import { useQuery, useQueryClient } from "@tanstack/react-query";
import { fieldLimits } from "@zack/core/text-limits";
import {
  type FormEvent,
  Fragment,
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useLanguage } from "../i18n";
import { useMac } from "../keyboard/registry";
import { useOpenTask } from "../shell/shell-state";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import {
  IconArrowUp,
  IconCheck,
  IconChevron,
  IconClose,
  IconComment,
  IconCopy,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { toast } from "../ui/Toast";
import { Tooltip } from "../ui/Tooltip";

/**
 * Team and agent chat: one sheet of glass at the right edge, opened with
 * ⌘J or the small pill in the corner. Everything runs over the relay
 * (`/api/v1/relay/*`): the same channels an agent reaches from any machine
 * with `zack chat`. A notification lands here through `#chat=<channel>`.
 */

type Actor = {
  id: string;
  handle: string;
  name: string;
  kind: "human" | "agent";
  color?: string | null;
  lastSeenAt?: string | null;
  listening?: boolean;
};
type Message = {
  id: string;
  channel: string;
  body: string;
  createdAt: string;
  replyToId: string | null;
  sender: Actor;
  recipient: Actor | null;
  task: number | null;
};
type Channels = {
  me: string;
  channels: {
    channel: string;
    with: Actor | null;
    count: number;
    latest: Message | null;
  }[];
  actors: Actor[];
};
/** A message on its way: shown in the thread before the relay confirms it. */
type Pending = { key: string; channel: string; body: string; at: number };

const copy = {
  de: {
    open: "Chat öffnen",
    title: "Chat",
    close: "Chat schließen",
    rooms: "Räume",
    team: "Team",
    agents: "Agents",
    empty: "Noch keine Nachrichten. Schreib die erste.",
    placeholder: (to: string) => `Nachricht an ${to}`,
    send: "Senden",
    sending: "wird gesendet",
    listening: "hört zu",
    agentsListening: "Agents hören zu",
    seen: "zuletzt",
    connect: "Agent verbinden",
    copy: "Befehl kopieren",
    copied: "Befehl kopiert",
    failed: "Nicht gesendet. Prüf die Verbindung.",
    loadFailed: "Nachrichten nicht geladen.",
    retry: "Erneut versuchen",
    private: "Nur ihr zwei seht das.",
  },
  en: {
    open: "Open chat",
    title: "Chat",
    close: "Close chat",
    rooms: "Rooms",
    team: "Team",
    agents: "Agents",
    empty: "No messages yet. Write the first one.",
    placeholder: (to: string) => `Message ${to}`,
    send: "Send",
    sending: "sending",
    listening: "listening",
    agentsListening: "Agents are listening",
    seen: "last seen",
    connect: "Connect an agent",
    copy: "Copy command",
    copied: "Command copied",
    failed: "Not sent. Check the connection.",
    loadFailed: "Messages didn't load.",
    retry: "Try again",
    private: "Only the two of you see this.",
  },
} as const;
type Copy = (typeof copy)[keyof typeof copy];

/** Messages closer than this from the same sender read as one burst. */
const BURST_MS = 5 * 60_000;

async function parseRelayResponse<T>(response: Response): Promise<T> {
  const result = await response.json().catch(() => null);
  if (!result?.ok) throw new Error(result?.error?.message ?? "relay");
  return result.data as T;
}

async function fetchRelayChannels(): Promise<Channels> {
  const response = await fetch("/api/v1/relay/channels", {
    headers: { accept: "application/json" },
  });
  return parseRelayResponse<Channels>(response);
}

async function fetchRelayMessages(
  channel: string,
): Promise<{ channel: string; messages: Message[] }> {
  const response = await fetch("/api/v1/relay/messages", {
    method: "POST",
    headers: {
      accept: "application/json",
      "content-type": "application/json",
    },
    body: JSON.stringify(
      channel.startsWith("@") ? { with: channel } : { channel },
    ),
  });
  return parseRelayResponse<{ channel: string; messages: Message[] }>(response);
}

/** `dm:…` reads as the other person; task and project channels as Z-12 and #slug. */
function label(channel: string, partner: Actor | null | undefined) {
  if (channel.startsWith("dm:")) return partner ? `@${partner.handle}` : "@";
  return channel
    .replace(/^task:/, "Z-")
    .replace(/^project:/, "#")
    .replace(/^room:/, "# ");
}

function time(iso: string, language: string) {
  return new Date(iso).toLocaleTimeString(language, {
    hour: "2-digit",
    minute: "2-digit",
  });
}

function ago(iso: string | null | undefined, language: string) {
  if (!iso) return "";
  const minutes = Math.round((Date.now() - Date.parse(iso)) / 60_000);
  const format = new Intl.RelativeTimeFormat(language, {
    numeric: "auto",
    style: "narrow",
  });
  if (minutes < 60) return format.format(-minutes, "minute");
  if (minutes < 60 * 48)
    return format.format(-Math.round(minutes / 60), "hour");
  return format.format(-Math.round(minutes / 1440), "day");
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
  const parts: ReactNode[] = [];
  let last = 0;
  for (const match of text.matchAll(/\bZ-(\d{1,9})\b/g)) {
    const at = match.index ?? 0;
    if (at > last) parts.push(text.slice(last, at));
    const num = Number(match[1]);
    parts.push(
      <button
        key={`${at}-${num}`}
        type="button"
        onClick={() => openTask(num)}
        className="press mx-px inline-flex h-[1.45em] items-center rounded-full bg-strom/14 px-1.5 align-[0.06em] font-mono text-[0.86em] font-medium text-strom-ink shadow-[inset_0_0_0_1px_color-mix(in_oklab,var(--color-strom)_32%,transparent)] outline-none transition-[background-color,transform] duration-150 ease-out hover-fine:bg-strom/24 focus-visible:outline-solid"
      >
        {match[0]}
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
 * Opens the chat from anywhere (the phone's "Mehr" sheet): the drawer
 * listens for `#chat=<channel>`, so no state has to be shared.
 */
export function openChat(channel = "room:team") {
  window.location.hash = `chat=${encodeURIComponent(channel)}`;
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

function useHashChannel(open: (channel: string) => void) {
  useEffect(() => {
    const read = () => {
      const match = /^#chat=(.+)$/.exec(window.location.hash);
      if (!match) return;
      open(decodeURIComponent(match[1]));
      history.replaceState(
        null,
        "",
        window.location.pathname + window.location.search,
      );
    };
    read();
    window.addEventListener("hashchange", read);
    return () => window.removeEventListener("hashchange", read);
  }, [open]);
}

/** ⌘J on a Mac, Ctrl J elsewhere. */
function useChatKeys() {
  return [useMac() ? "⌘" : "Ctrl", "J"];
}

export function RelayDrawer() {
  const language = useLanguage() === "de" ? "de" : "en";
  const t = copy[language];
  const keys = useChatKeys();
  const [open, setOpen] = useState(false);
  const [channel, setChannel] = useState("room:team");
  const show = useCallback((next?: string) => {
    if (next) setChannel(next);
    setOpen(true);
  }, []);
  useHashChannel(show);
  // Who is around, fetched quietly in the foreground, so the pill can say
  // that an agent is listening before anyone opens the chat.
  const presence = useQuery({
    queryKey: ["relay", "channels"],
    queryFn: fetchRelayChannels,
    staleTime: 60_000,
    refetchInterval: 120_000,
    retry: false,
  });
  const live = !!presence.data?.actors.some(
    (a) => a.kind === "agent" && a.listening && a.id !== presence.data?.me,
  );

  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (
        (event.metaKey || event.ctrlKey) &&
        !event.altKey &&
        !event.shiftKey &&
        event.key.toLowerCase() === "j"
      ) {
        event.preventDefault();
        setOpen((value) => !value);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <>
      <Tooltip
        side="left"
        content={
          <span className="flex items-center gap-2">
            {t.open}
            <Kbd keys={keys} />
          </span>
        }
      >
        <button
          type="button"
          aria-label={live ? `${t.open}. ${t.agentsListening}` : t.open}
          aria-expanded={open}
          aria-keyshortcuts="Meta+J Control+J"
          onClick={() => setOpen((value) => !value)}
          className={cx(
            "glass-float press fixed right-4 bottom-5 z-20 flex size-11 items-center justify-center rounded-full text-text-2 outline-none transition-[opacity,color,transform,scale] duration-150 ease-out hover-fine:text-text focus-visible:outline-solid",
            // A phone reaches the chat from "Mehr": nothing floats over rows.
            "max-md:hidden",
            open && "pointer-events-none scale-90 opacity-0",
          )}
        >
          <IconComment size={20} />
          {live && (
            <span
              aria-hidden="true"
              className="live-dot absolute top-[9px] right-[9px] [--dot:7px] shadow-[0_0_0_2px_var(--color-raised)]"
            />
          )}
        </button>
      </Tooltip>
      {open && (
        <Drawer
          channel={channel}
          setChannel={setChannel}
          close={() => setOpen(false)}
          t={t}
          keys={keys}
          language={language}
        />
      )}
    </>
  );
}

function Drawer({
  channel,
  setChannel,
  close,
  t,
  keys,
  language,
}: {
  channel: string;
  setChannel: (channel: string) => void;
  close: () => void;
  t: Copy;
  keys: string[];
  language: "de" | "en";
}) {
  const queries = useQueryClient();
  const directory = useQuery({
    queryKey: ["relay", "channels"],
    queryFn: fetchRelayChannels,
  });
  const thread = useQuery({
    queryKey: ["relay", "messages", channel],
    queryFn: () => fetchRelayMessages(channel),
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
      queries.setQueryData<{ channel: string; messages: Message[] }>(
        ["relay", "messages", channel],
        (previous) =>
          previous &&
          previous.channel === message.channel &&
          !previous.messages.some((m) => m.id === message.id)
            ? { ...previous, messages: [...previous.messages, message] }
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
  // Follow the conversation while the reader is at its end; someone who
  // scrolled up to read stays where they are. A newly opened thread lands
  // at its end at once.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new thread starts at its end
  useLayoutEffect(() => {
    settled.current = true;
  }, [current]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: scroll when the thread or its length changes
  useLayoutEffect(() => {
    const element = list.current;
    if (!element) return;
    if (settled.current) element.scrollTop = element.scrollHeight;
  }, [count, current]);

  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [close]);

  const rooms = (directory.data?.channels ?? []).filter(
    (c) => !c.channel.startsWith("dm:"),
  );
  const people = actors.filter((a) => a.id !== me && a.kind === "human");
  const agents = actors.filter((a) => a.id !== me && a.kind === "agent");
  const handle = byId.get(me ?? "")?.handle;
  const hint = `zack chat listen${handle ? ` --with @${handle}` : ""}`;

  return (
    <>
      {/* On a phone the chat is a sheet over a dimmed page; on a wide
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
        className="phone-sheet glass-sheet rim fixed z-30 flex overflow-hidden bg-sheet drawer-in max-md:inset-x-0 max-md:top-[calc(var(--safe-top,0px)+10px)] max-md:bottom-[var(--keyboard,0px)] max-md:rounded-t-[30px] md:top-3 md:right-3 md:bottom-3 md:w-[min(760px,calc(100vw-24px))] md:rounded-window"
      >
        <nav className="flex w-56 shrink-0 flex-col gap-4 overflow-y-auto overscroll-contain border-r border-line p-3 no-scrollbar max-md:hidden">
          <Section title={t.rooms}>
            {rooms.map((c) => (
              <Entry
                key={c.channel}
                active={current === c.channel}
                onClick={() => setChannel(c.channel)}
              >
                <span className="grid w-5 shrink-0 place-items-center font-mono text-[13px] text-text-3">
                  #
                </span>
                <span className="truncate">
                  {label(c.channel, null).replace(/^# /, "")}
                </span>
              </Entry>
            ))}
          </Section>
          {people.length > 0 && (
            <Section title={t.team}>
              {people.map((a) => (
                <Entry
                  key={a.id}
                  active={partner?.id === a.id}
                  onClick={() => setChannel(`@${a.handle}`)}
                >
                  <Avatar actor={a} size="xs" />
                  <span className="truncate">{a.name}</span>
                </Entry>
              ))}
            </Section>
          )}
          {agents.length > 0 && (
            <Section title={t.agents}>
              {agents.map((a) => (
                <Entry
                  key={a.id}
                  active={partner?.id === a.id}
                  onClick={() => setChannel(`@${a.handle}`)}
                  title={
                    a.listening
                      ? t.listening
                      : a.lastSeenAt
                        ? `${t.seen} ${ago(a.lastSeenAt, language)}`
                        : undefined
                  }
                >
                  <Avatar actor={a} size="xs" />
                  <span className="min-w-0 flex-1 truncate font-mono text-meta">
                    @{a.handle}
                  </span>
                  {a.listening ? (
                    <span className="flex shrink-0 items-center pr-1">
                      <span aria-hidden="true" className="live-dot" />
                      <span className="sr-only">{t.listening}</span>
                    </span>
                  ) : (
                    a.lastSeenAt && (
                      <span className="shrink-0 text-[11.5px] text-text-3 tabular-nums">
                        {ago(a.lastSeenAt, language)}
                      </span>
                    )
                  )}
                </Entry>
              ))}
            </Section>
          )}
          <Connect hint={hint} t={t} />
        </nav>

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
                  : label(current, null)}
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
            <select
              aria-label={t.title}
              value={current}
              onChange={(event) => setChannel(event.target.value)}
              className="select-field well ml-auto h-10 max-w-40 rounded-control pl-3 text-meta md:hidden"
            >
              {rooms.map((c) => (
                <option key={c.channel} value={c.channel}>
                  {label(c.channel, null)}
                </option>
              ))}
              {[...people, ...agents].map((a) => (
                <option key={a.id} value={`@${a.handle}`}>
                  @{a.handle}
                </option>
              ))}
              {!rooms.some((c) => c.channel === current) &&
                !current.startsWith("dm:") && (
                  <option value={current}>{label(current, null)}</option>
                )}
              {current.startsWith("dm:") && (
                <option value={current}>{label(current, partner)}</option>
              )}
            </select>
            <Kbd keys={keys} className="ml-auto max-md:hidden" />
            <Button
              variant="ghost"
              size="sm"
              square
              aria-label={t.close}
              onClick={close}
              className="max-md:size-11"
            >
              <IconClose size={16} />
            </Button>
          </header>

          <div
            ref={list}
            onScroll={(event) => {
              const element = event.currentTarget;
              settled.current =
                element.scrollHeight -
                  element.scrollTop -
                  element.clientHeight <
                48;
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
              partner ? `@${partner.handle}` : label(current, null),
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
              queries.setQueryData<{ channel: string; messages: Message[] }>(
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

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-0.5">
      <h3 className="px-2 pb-1 text-eyebrow font-semibold text-text-3">
        {title}
      </h3>
      {children}
    </div>
  );
}

function Entry({
  active,
  onClick,
  title,
  children,
}: {
  active: boolean;
  onClick: () => void;
  title?: string;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      title={title}
      aria-current={active ? "true" : undefined}
      className={cx(
        "flex h-9 min-w-0 items-center gap-2 rounded-control px-2 text-left text-body text-text-2 outline-none transition-[background-color,color] duration-150 ease-out hover-fine:bg-fill-1 hover-fine:text-text active:bg-fill-2 focus-visible:outline-solid pointer-coarse:h-11",
        active && "glass-lit text-text",
      )}
    >
      {children}
    </button>
  );
}

/**
 * `zack chat listen`, folded away until someone wants it: one tap copies
 * the command, and the icon confirms it.
 */
function Connect({ hint, t }: { hint: string; t: Copy }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1600);
    return () => clearTimeout(timer);
  }, [copied]);
  return (
    <details className="group/connect mt-auto">
      <summary className="flex h-8 list-none items-center gap-1.5 rounded-[8px] px-2 text-eyebrow font-medium text-text-3 outline-none transition-colors duration-150 hover-fine:text-text-2 focus-visible:outline-solid [&::-webkit-details-marker]:hidden">
        <IconChevron
          size={11}
          className="shrink-0 transition-[rotate] duration-150 ease-out group-open/connect:rotate-90"
        />
        <span className="truncate">{t.connect}</span>
      </summary>
      <button
        type="button"
        aria-label={copied ? t.copied : t.copy}
        onClick={() => {
          void navigator.clipboard?.writeText(hint);
          setCopied(true);
          toast(t.copied);
        }}
        className="well press mt-1.5 flex w-full items-center gap-2 rounded-control px-2.5 py-2 text-left font-mono text-[12px] text-text-2 outline-none transition-[color,transform] duration-150 hover-fine:text-text focus-visible:outline-solid"
      >
        <span className="min-w-0 flex-1 break-all">{hint}</span>
        {copied ? (
          <IconCheck size={14} className="shrink-0 text-minze" />
        ) : (
          <IconCopy size={14} className="shrink-0" />
        )}
      </button>
    </details>
  );
}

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
          // An agent's words carry the Schimmer, never a person's colour.
          agent && "schimmer-ring [--schimmer-width:1px] before:opacity-70",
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
