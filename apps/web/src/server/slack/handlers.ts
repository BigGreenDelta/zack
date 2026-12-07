import { schema } from "@zack/core";
import { sql } from "drizzle-orm";
import { getRuntime } from "../runtime.server";
import { slackConfig } from "./config";
import { verifySlackSignature } from "./signature";
import { runSlackJobs } from "./worker";

const ack = () => new Response(null, { status: 200 });
const invalid = () => new Response(null, { status: 400 });
const slackId = (id: unknown): id is string =>
  typeof id === "string" && /^[A-Z0-9]{2,40}$/u.test(id);
const timestamp = (value: unknown): value is string =>
  typeof value === "string" && /^\d{1,12}\.\d{1,9}$/u.test(value);

type SlackEnvelope = {
  type?: unknown;
  challenge?: unknown;
  team_id?: unknown;
  event_id?: unknown;
  api_app_id?: unknown;
  authorizations?: unknown;
  event?: {
    type?: unknown;
    bot_id?: unknown;
    subtype?: unknown;
    user?: unknown;
    channel?: unknown;
    ts?: unknown;
    thread_ts?: unknown;
    text?: unknown;
  };
};

async function readBytes(request: Request) {
  const chunks: Uint8Array[] = [];
  let size = 0;
  const reader = request.body?.getReader();
  if (reader) {
    try {
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        size += value.length;
        if (size > 256_000) {
          void reader.cancel().catch(() => undefined);
          return;
        }
        chunks.push(value);
      }
    } finally {
      reader.releaseLock();
    }
  }
  return Buffer.concat(chunks, size);
}

export async function receiveSlack(
  request: Request,
  mode: "events" | "commands",
) {
  const config = slackConfig();
  if (!config) return new Response(null, { status: 404 });
  const raw = await readBytes(request);
  if (!raw) return new Response(null, { status: 413 });
  if (!verifySlackSignature(request.headers, raw, config.signingSecret))
    return new Response(null, { status: 401 });

  let id: string;
  let payload: Record<string, string>;
  if (mode === "events") {
    let envelope: SlackEnvelope;
    try {
      envelope = JSON.parse(raw.toString("utf8"));
    } catch {
      return invalid();
    }
    if (!envelope || typeof envelope !== "object") return invalid();
    if (envelope.type === "url_verification")
      return typeof envelope.challenge === "string"
        ? Response.json({ challenge: envelope.challenge })
        : invalid();
    const event = envelope.event;
    if (
      envelope.type !== "event_callback" ||
      event?.type !== "app_mention" ||
      event.bot_id ||
      event.subtype
    )
      return ack();
    if (
      !slackId(envelope.team_id) ||
      !slackId(envelope.event_id) ||
      !slackId(event.user) ||
      !slackId(event.channel) ||
      !timestamp(event.ts) ||
      (event.thread_ts != null && !timestamp(event.thread_ts)) ||
      typeof event.text !== "string"
    )
      return invalid();
    if (
      (config.teamId && config.teamId !== envelope.team_id) ||
      (config.appId && config.appId !== envelope.api_app_id)
    )
      return new Response(null, { status: 403 });
    const botUser = Array.isArray(envelope.authorizations)
      ? envelope.authorizations.find((authorization) => authorization?.is_bot)
          ?.user_id
      : undefined;
    id = `${envelope.team_id}:event:${envelope.event_id}`;
    payload = {
      kind: "mention",
      team: envelope.team_id,
      user: event.user,
      channel: event.channel,
      ts: event.ts,
      threadTs: event.thread_ts ?? "",
      text: event.text,
      botUser: slackId(botUser) ? botUser : "",
    };
  } else {
    const form = new URLSearchParams(raw.toString("utf8"));
    const team = form.get("team_id");
    const user = form.get("user_id");
    const channel = form.get("channel_id");
    const trigger = form.get("trigger_id");
    if (
      form.get("command") !== "/zack" ||
      !slackId(team) ||
      !slackId(user) ||
      !slackId(channel) ||
      !trigger ||
      !/^[\w.]{1,255}$/u.test(trigger)
    )
      return invalid();
    if (
      (config.teamId && config.teamId !== team) ||
      (config.appId && config.appId !== form.get("api_app_id"))
    )
      return new Response(null, { status: 403 });
    const text = form.get("text")?.trim();
    if (!text)
      return Response.json({
        response_type: "ephemeral",
        text: "So geht’s: /zack Angebot prüfen",
      });
    id = `${team}:command:${trigger}`;
    payload = { kind: "command", team, user, channel, text };
  }

  // Acknowledge only after the invocation has been recorded durably.
  const enqueue = async () => {
    const runtime = await getRuntime();
    await runtime.db.transaction(async (db) => {
      await db.execute(sql`set local statement_timeout = '1400ms'`);
      await db
        .insert(schema.slackJob)
        .values({ id, payload })
        .onConflictDoNothing();
    });
    void runSlackJobs(runtime, config).catch(() =>
      console.error("Zack konnte Slack-Aufträge nicht verarbeiten."),
    );
    return ack();
  };
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      enqueue(),
      new Promise<Response>((resolve) => {
        timer = setTimeout(
          () => resolve(new Response(null, { status: 503 })),
          2_400,
        );
      }),
    ]);
  } catch {
    return new Response(null, { status: 503 });
  } finally {
    clearTimeout(timer);
  }
}
