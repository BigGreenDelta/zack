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

/**
 * This message and what came before it in its conversation is read, on every
 * device of mine. A failure leaves the mark, and the next opening tries again.
 */
export async function markRead(queries: QueryClient, messageId: string) {
  const { read } = await fetch("/api/v1/relay/read", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ messageId }),
  })
    .then((response) => parseRelayResponse<{ read: number }>(response))
    .catch(() => ({ read: 0 }));
  if (read)
    await queries.invalidateQueries({ queryKey: channelsQuery.queryKey });
}

const OPEN = "zack:chat";

/** Opens the chat on the newest unread conversation, else where it last was. */
export const openChat = () => window.dispatchEvent(new Event(OPEN));

export function onOpenChat(open: () => void) {
  window.addEventListener(OPEN, open);
  return () => window.removeEventListener(OPEN, open);
}
