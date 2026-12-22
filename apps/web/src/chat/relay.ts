import {
  type QueryClient,
  queryOptions,
  useQuery,
} from "@tanstack/react-query";

/**
 * What the chat and the shell share about the relay (`/api/v1/relay/*`):
 * who is around, what is unread, and how to open the chat from anywhere. The drawer itself
 * is in `RelayDrawer.tsx`.
 */

export type Actor = {
  id: string;
  handle: string;
  name: string;
  kind: "human" | "agent";
  color?: string | null;
  lastSeenAt?: string | null;
  listening?: boolean;
};
export type Message = {
  id: string;
  channel: string;
  body: string;
  createdAt: string;
  replyToId: string | null;
  sender: Actor;
  recipient: Actor | null;
  task: number | null;
};
export type Thread = {
  channel: string;
  messages: Message[];
  /** Every message here I have not seen, oldest first, loaded or not. */
  unread?: string[];
};
export type Channels = {
  me: string;
  channels: {
    channel: string;
    with: Actor | null;
    count: number;
    latest: Message | null;
    /** Messages to me I have not opened. */
    unread?: number;
  }[];
  actors: Actor[];
};

export async function parseRelayResponse<T>(response: Response): Promise<T> {
  const result = await response.json().catch(() => null);
  if (!result?.ok) throw new Error(result?.error?.message ?? "relay");
  return result.data as T;
}

export const channelsQuery = queryOptions({
  queryKey: ["relay", "channels"],
  queryFn: async (): Promise<Channels> => {
    const response = await fetch("/api/v1/relay/channels", {
      headers: { accept: "application/json" },
    });
    return parseRelayResponse<Channels>(response);
  },
});

/**
 * The directory for the shell, fetched quietly: a failure only means no mark.
 * New messages arrive over the live stream (`useLiveInvalidation`).
 */
export const useChatDirectory = () =>
  useQuery({
    ...channelsQuery,
    staleTime: 60_000,
    refetchInterval: 120_000,
    retry: false,
  }).data;

export const unreadCount = (directory: Channels | undefined) =>
  directory?.channels.reduce((sum, c) => sum + (c.unread ?? 0), 0) ?? 0;

export const useChatUnread = () => unreadCount(useChatDirectory());

/** The conversation to open first: the newest unread one. */
export const newestUnread = (directory: Channels | undefined) =>
  directory?.channels.find((c) => c.unread)?.channel;

/** A thread counts only while it can be opened: work can take that away. */
export const threadUnread = (directory: Channels | undefined) =>
  !!directory?.channels.some(
    (c) => c.unread && /^(?:task|project):/.test(c.channel),
  );

/**
 * A page of the newest messages, joined to what was loaded further up, then
 * older pages until the oldest unread message is there: what counts as
 * unread can always be reached by scrolling.
 */
export async function loadThread(
  previous: Thread | undefined,
  fetchPage: (before?: string) => Promise<Thread>,
): Promise<Thread> {
  const page = await fetchPage();
  let { messages } = page;
  const joint = previous?.messages.findIndex((m) => m.id === messages[0]?.id);
  if (previous && joint && joint > 0)
    messages = [...previous.messages.slice(0, joint), ...messages];
  const oldest = page.unread?.[0];
  while (oldest && !messages.some((m) => m.id === oldest)) {
    const older = (await fetchPage(messages[0]?.id)).messages;
    if (!older.length) break;
    messages = [...older, ...messages];
  }
  return { ...page, messages };
}

/**
 * These messages were in view: they are read on every device of mine.
 * False when it was not stored; the marks then stay.
 */
export async function markRead(queries: QueryClient, messageIds: string[]) {
  const read = await fetch("/api/v1/relay/read", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ messageIds }),
  })
    .then((response) => parseRelayResponse<{ read: number }>(response))
    .catch(() => null);
  if (read?.read)
    void queries.invalidateQueries({ queryKey: channelsQuery.queryKey });
  return !!read;
}

const OPEN = "zack:chat";

/** Opens the chat on the newest unread conversation, else where it last was. */
export const openChat = () => window.dispatchEvent(new Event(OPEN));

export function onOpenChat(open: () => void) {
  window.addEventListener(OPEN, open);
  return () => window.removeEventListener(OPEN, open);
}
