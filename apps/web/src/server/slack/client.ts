import type { SlackConfig } from "./config";

export type SlackMessage = {
  user?: string;
  type?: string;
  subtype?: string;
  bot_id?: string;
  ts: string;
  text?: string;
};

type SlackUser = {
  id: string;
  team_id?: string;
  deleted?: boolean;
  is_bot?: boolean;
  is_stranger?: boolean;
  real_name?: string;
  profile?: { real_name?: string; display_name?: string; email?: string };
};

export class SlackApiError extends Error {
  constructor(
    readonly code: string,
    readonly retryAfter = 0,
  ) {
    super("Slack Web API request failed.");
  }
}

export function slackClient(config: SlackConfig) {
  async function call<Result>(
    method: string,
    args: Record<string, string | boolean>,
    write = false,
  ) {
    const url = new URL(method, `${config.baseUrl.replace(/\/$/, "")}/`);
    const headers = { Authorization: `Bearer ${config.token}` };
    const query = new URLSearchParams(
      Object.entries(args).map(([key, value]) => [key, String(value)]),
    );
    if (!write) url.search = query.toString();
    const response = await fetch(url, {
      method: write ? "POST" : "GET",
      headers,
      body: write ? query : undefined,
      signal: AbortSignal.timeout(5_000),
      redirect: "error",
    });
    if (response.status === 429)
      throw new SlackApiError(
        "ratelimited",
        Number(response.headers.get("retry-after")) || 30,
      );
    if (!response.ok) throw new SlackApiError("http_error");
    const result = (await response.json()) as Result & {
      ok: boolean;
      error?: string;
    };
    if (!result.ok) throw new SlackApiError(result.error ?? "unknown_error");
    return result;
  }

  return {
    async user(id: string) {
      return (await call<{ user: SlackUser }>("users.info", { user: id })).user;
    },
    async thread(channel: string, ts: string) {
      const messages: SlackMessage[] = [];
      let cursor = "";
      for (let page = 0; page < 5; page++) {
        const response = await call<{
          messages: SlackMessage[];
          response_metadata?: { next_cursor?: string };
        }>("conversations.replies", {
          channel,
          ts,
          limit: "100",
          ...(cursor ? { cursor } : {}),
        });
        messages.push(...response.messages);
        cursor = response.response_metadata?.next_cursor ?? "";
        if (
          !cursor ||
          messages.reduce(
            (total, message) => total + (message.text?.length ?? 0),
            0,
          ) >= 200_000
        )
          break;
      }
      return messages;
    },
    async reply(channel: string, ts: string, text: string) {
      await call(
        "chat.postMessage",
        {
          channel,
          thread_ts: ts,
          text,
          unfurl_links: false,
          unfurl_media: false,
        },
        true,
      );
    },
    async privateReply(channel: string, user: string, text: string) {
      await call("chat.postEphemeral", { channel, user, text }, true);
    },
  };
}

export type SlackClient = ReturnType<typeof slackClient>;

export function escapeSlack(text: string) {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}
