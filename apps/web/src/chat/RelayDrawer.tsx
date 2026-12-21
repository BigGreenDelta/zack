import { useQuery, useQueryClient } from "@tanstack/react-query";
import { fieldLimits } from "@zack/core/text-limits";
import {
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useLanguage } from "../i18n";
import { useOpenTask } from "../shell/shell-state";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconArrowUp, IconClose, IconComment, IconCopy } from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { toast } from "../ui/Toast";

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
    listening: "hört zu",
    seen: "zuletzt",
    connect: "Agent von überall verbinden",
    copied: "Befehl kopiert",
    failed: "Nicht gesendet. Prüf die Verbindung.",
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
    listening: "listening",
    seen: "last seen",
    connect: "Connect an agent from anywhere",
    copied: "Command copied",
    failed: "Not sent. Check the connection.",
    private: "Only the two of you see this.",
  },
} as const;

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
  const format = new Intl.RelativeTimeFormat(language, { numeric: "auto" });
  if (minutes < 60) return format.format(-minutes, "minute");
  if (minutes < 60 * 48)
    return format.format(-Math.round(minutes / 60), "hour");
  return format.format(-Math.round(minutes / 1440), "day");
}

/** Z-12 in a message opens the task. */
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
        className="rounded-[4px] font-mono text-strom-ink underline decoration-strom/40 underline-offset-2 outline-none hover-fine:decoration-strom focus-visible:outline-solid"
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

export function RelayDrawer() {
  const language = useLanguage() === "de" ? "de" : "en";
  const t = copy[language];
  const [open, setOpen] = useState(false);
  const [channel, setChannel] = useState("room:team");
  const show = useCallback((next?: string) => {
    if (next) setChannel(next);
    setOpen(true);
  }, []);
  useHashChannel(show);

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
      <button
        type="button"
        aria-label={t.open}
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
        className={cx(
          "glass-float press fixed right-4 z-20 flex size-11 items-center justify-center rounded-full text-text-2 outline-none transition-[opacity,color,transform] duration-150 ease-out hover-fine:text-text focus-visible:outline-solid",
          "bottom-[calc(var(--dock-bottom,12px)+76px)] md:bottom-5",
          open && "pointer-events-none opacity-0",
        )}
      >
        <IconComment size={20} />
      </button>
      {open && (
        <Drawer
          channel={channel}
          setChannel={setChannel}
          close={() => setOpen(false)}
          t={t}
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
  language,
}: {
  channel: string;
  setChannel: (channel: string) => void;
  close: () => void;
  t: (typeof copy)[keyof typeof copy];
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

  const list = useRef<HTMLDivElement>(null);
  const count = thread.data?.messages.length ?? 0;
  // biome-ignore lint/correctness/useExhaustiveDependencies: scroll down when a message arrives
  useEffect(() => {
    list.current?.scrollTo({ top: list.current.scrollHeight });
  }, [count]);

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
    <aside
      aria-label={t.title}
      className="glass-sheet rim fixed z-30 flex overflow-hidden rounded-window bg-sheet max-md:inset-x-2 max-md:top-[calc(var(--safe-top,0px)+8px)] max-md:bottom-2 md:top-3 md:right-3 md:bottom-3 md:w-[min(760px,calc(100vw-24px))] rise-in"
    >
      <nav className="flex w-56 shrink-0 flex-col gap-4 overflow-y-auto border-r border-line p-3 max-md:hidden">
        <Section title={t.rooms}>
          {rooms.map((c) => (
            <Entry
              key={c.channel}
              active={current === c.channel}
              onClick={() => setChannel(c.channel)}
            >
              <span className="font-mono text-text-3">#</span>
              <span className="truncate">
                {label(c.channel, null).replace(/^# /, "")}
              </span>
            </Entry>
          ))}
        </Section>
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
              <span className="truncate font-mono text-meta">@{a.handle}</span>
              {a.listening && (
                <span className="ml-auto flex shrink-0 items-center">
                  <span
                    aria-hidden="true"
                    className="size-1.5 rounded-full bg-minze"
                  />
                  <span className="sr-only">{t.listening}</span>
                </span>
              )}
            </Entry>
          ))}
        </Section>
        <button
          type="button"
          onClick={() => {
            void navigator.clipboard?.writeText(hint);
            toast(t.copied);
          }}
          className="well mt-auto flex flex-col items-start gap-1 rounded-control p-2.5 text-left outline-none focus-visible:outline-solid"
        >
          <span className="text-eyebrow text-text-3">{t.connect}</span>
          <span className="flex w-full items-center gap-2 font-mono text-[12px] text-text-2">
            <span className="truncate">{hint}</span>
            <IconCopy size={14} className="ml-auto shrink-0" />
          </span>
        </button>
      </nav>

      <section className="flex min-w-0 flex-1 flex-col">
        <header className="flex min-h-[60px] shrink-0 items-center gap-3 border-b border-line px-4">
          {partner && <Avatar actor={partner} size="sm" />}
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
            {partner && <p className="text-meta text-text-3">{t.private}</p>}
          </div>
          <select
            aria-label={t.title}
            value={current}
            onChange={(event) => setChannel(event.target.value)}
            className="select-field ml-auto h-9 max-w-40 md:hidden"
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
          <Kbd keys={["⌘", "J"]} className="ml-auto max-md:hidden" />
          <Button
            variant="ghost"
            size="sm"
            square
            aria-label={t.close}
            onClick={close}
          >
            <IconClose size={16} />
          </Button>
        </header>

        <div
          ref={list}
          className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto overscroll-contain px-4 py-4"
        >
          {thread.data && !thread.data.messages.length && (
            <p className="m-auto text-body text-text-3">{t.empty}</p>
          )}
          {thread.data?.messages.map((message) => (
            <MessageRow
              key={message.id}
              message={message}
              mine={message.sender.id === me}
              language={language}
            />
          ))}
        </div>

        <Composer
          channel={current}
          placeholder={t.placeholder(
            partner ? `@${partner.handle}` : label(current, null),
          )}
          sendLabel={t.send}
          failed={t.failed}
          onSent={(message) => {
            queries.setQueryData<{ channel: string; messages: Message[] }>(
              ["relay", "messages", channel],
              (previous) =>
                previous && !previous.messages.some((m) => m.id === message.id)
                  ? { ...previous, messages: [...previous.messages, message] }
                  : previous,
            );
            void queries.invalidateQueries({ queryKey: ["relay", "channels"] });
          }}
        />
      </section>
    </aside>
  );
}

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
        "flex h-9 min-w-0 items-center gap-2 rounded-control px-2 text-left text-body text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid pointer-coarse:h-11",
        active && "glass-lit text-text",
      )}
    >
      {children}
    </button>
  );
}

function MessageRow({
  message,
  mine,
  language,
}: {
  message: Message;
  mine: boolean;
  language: string;
}) {
  const agent = message.sender.kind === "agent";
  return (
    <div className={cx("flex gap-2.5", mine && "flex-row-reverse")}>
      <Avatar actor={message.sender} size="sm" me={mine} />
      <div
        className={cx(
          "relative flex max-w-[78%] min-w-0 flex-col gap-1 rounded-card px-3 py-2",
          mine ? "bg-fill-2" : "bg-fill-1",
          // An agent's words carry the Schimmer, never a person's colour.
          agent &&
            "before:absolute before:inset-y-2 before:left-0 before:w-[2px] before:rounded-full before:[background:var(--schimmer-line)] before:content-['']",
        )}
      >
        <span className="flex items-baseline gap-2 text-meta text-text-3">
          <span
            className={cx(
              "font-semibold text-text-2",
              agent && "font-mono font-medium",
            )}
          >
            {agent ? `@${message.sender.handle}` : message.sender.name}
          </span>
          <time dateTime={message.createdAt} className="tabular">
            {time(message.createdAt, language)}
          </time>
        </span>
        <Body text={message.body} />
      </div>
    </div>
  );
}

function Composer({
  channel,
  placeholder,
  sendLabel,
  failed,
  onSent,
}: {
  channel: string;
  placeholder: string;
  sendLabel: string;
  failed: string;
  onSent: (message: Message) => void;
}) {
  // One draft per conversation: what was typed in a DM stays with that DM
  // when the reader switches to a room, and can only ever be sent there.
  const [drafts, setDrafts] = useState<Record<string, string>>({});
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
      // Clear only the sent draft, and keep it if it was edited meanwhile.
      setDrafts((previous) => {
        if (previous[target] !== draft) return previous;
        const { [target]: _sent, ...rest } = previous;
        return rest;
      });
      onSent(result.data as Message);
    } catch (error) {
      toast(error instanceof Error ? error.message : failed);
    } finally {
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
      className="flex shrink-0 items-end gap-2 border-t border-line p-3"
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
        className="well max-h-40 min-h-11 flex-1 resize-none rounded-control px-3 py-2.5 text-body text-text outline-none [field-sizing:content] placeholder:text-text-3 focus-visible:outline-solid max-md:text-[16px]"
      />
      <Button
        type="submit"
        variant="primary"
        square
        aria-label={sendLabel}
        disabled={busy || !text.trim()}
        className="size-11"
      >
        <IconArrowUp size={18} />
      </Button>
    </form>
  );
}
