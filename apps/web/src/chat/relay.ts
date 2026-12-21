import { queryOptions } from "@tanstack/react-query";

/**
 * What the chat and the shell share about the relay (`/api/v1/relay/*`):
 * who is around, and how to open the chat from anywhere. The drawer itself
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

const OPEN = "zack:chat";

/** Opens the chat on the conversation it was last on. */
export const openChat = () => window.dispatchEvent(new Event(OPEN));

export function onOpenChat(open: () => void) {
  window.addEventListener(OPEN, open);
  return () => window.removeEventListener(OPEN, open);
}
