import { isAreaOn, schema } from "@zack/core";
import { sql } from "drizzle-orm";
import { getRuntime } from "../runtime.server";
import { fingerprint, openActionView, openTaskModal } from "./actions";
import { slackClient } from "./client";
import { type SlackConfig, slackConfig } from "./config";
import { hasSession, sessionKey, stopSession } from "./conversation";
import { createUserLookup, unmappedHint } from "./identity";
import { verifySlackSignature } from "./signature";
import { runSlackJobs } from "./worker";

const ack = () => new Response(null, { status: 200 });
function invalid(reason: string) {
  console.warn("Slack request rejected", reason);
  return new Response(null, { status: 400 });
}
const slackId = (id: unknown): id is string =>
  typeof id === "string" && /^[A-Z0-9]{2,40}$/u.test(id);
const slackEventId = (id: unknown): id is string =>
  typeof id === "string" && /^Ev[A-Z0-9]{1,38}$/u.test(id);
const timestamp = (value: unknown): value is string =>
  typeof value === "string" && /^\d{1,12}\.\d{1,9}$/u.test(value);
const stopWords = /^\s*(?:stopp?|halt|abbrechen)[.!]?\s*$/iu;

type SlackEvent = {
  type?: unknown;
  bot_id?: unknown;
  subtype?: unknown;
  user?: unknown;
  channel?: unknown;
  channel_type?: unknown;
  ts?: unknown;
  thread_ts?: unknown;
  text?: unknown;
  tab?: unknown;
  files?: unknown;
  links?: unknown;
  message_ts?: unknown;
  event_ts?: unknown;
  source?: unknown;
};
type SlackEnvelope = {
  type?: unknown;
  challenge?: unknown;
  team_id?: unknown;
  context_team_id?: unknown;
  event_id?: unknown;
  api_app_id?: unknown;
  authorizations?: unknown;
  event?: SlackEvent;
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

type Job = { id: string; payload: Record<string, unknown> };
type Plan =
  | Job
  | Job[]
  | Response
  | (() => Promise<Response | Job | undefined>);

/** Runs the plan within Slack's 3-second budget; jobs are stored before the ack. */
async function settle(config: SlackConfig, plan: Plan) {
  const work = async () => {
    const runtime = await getRuntime();
    if (!(await isAreaOn(runtime.db, "slack"))) return ack();
    let result: Response | Job | Job[] | undefined =
      typeof plan === "function" ? await plan() : plan;
    if (result instanceof Response) return result;
    const jobs = result ? (Array.isArray(result) ? result : [result]) : [];
    result = undefined;
    if (jobs.length) {
      await runtime.db.transaction(async (db) => {
        await db.execute(sql`set local statement_timeout = '1400ms'`);
        await db.insert(schema.slackJob).values(jobs).onConflictDoNothing();
      });
      void runSlackJobs(runtime, config).catch(() =>
        console.error("Zack konnte Slack-Aufträge nicht verarbeiten."),
      );
    }
    return ack();
  };
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      work(),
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

function fileSummary(files: unknown) {
  if (!Array.isArray(files)) return undefined;
  return files.slice(0, 5).flatMap((file) =>
    file && typeof file === "object" && slackId(file.id)
      ? [
          {
            id: file.id,
            name: file.name,
            title: file.title,
            mimetype: file.mimetype,
            filetype: file.filetype,
            size: file.size,
            url_private_download: file.url_private_download,
            vtt: file.vtt,
            transcription: file.transcription,
          },
        ]
      : [],
  );
}

/** The Zack human behind a Slack user, checked before anything is touched. */
async function identify(config: SlackConfig, team: string, user: string) {
  const { db } = await getRuntime();
  const lookup = createUserLookup(db, slackClient(config), config, team);
  return (await lookup(user).catch(() => ({ actor: undefined }))).actor;
}

function eventPlan(
  config: SlackConfig,
  envelope: SlackEnvelope,
  team: string,
): Plan | undefined {
  const event = envelope.event;
  if (!event || typeof event !== "object" || Array.isArray(event))
    return invalid("event_payload");
  if (!slackEventId(envelope.event_id)) return invalid("event_id");
  const botUser = Array.isArray(envelope.authorizations)
    ? envelope.authorizations.find((authorization) => authorization?.is_bot)
        ?.user_id
    : undefined;
  const bot = slackId(botUser) ? botUser : undefined;
  const eventKey = `${team}:event:${envelope.event_id}`;

  switch (event.type) {
    case "agent_session_stopped": {
      if (
        !slackId(event.channel) ||
        !timestamp(event.thread_ts) ||
        !slackId(event.user)
      )
        return ack();
      const key = sessionKey(team, event.channel, event.thread_ts);
      const user = event.user;
      const before = timestamp(event.event_ts)
        ? Number(event.event_ts)
        : Date.now() / 1000;
      return async () => {
        const actor = await identify(config, team, user);
        // Only the person whose turn is running can stop it.
        if (actor)
          await stopSession((await getRuntime()).db, key, {
            actorId: actor.id,
            before,
          });
        return ack();
      };
    }
    case "app_home_opened":
      return event.tab === "home" && slackId(event.user)
        ? { id: eventKey, payload: { kind: "home", team, user: event.user } }
        : ack();
    case "link_shared": {
      const channel = event.channel;
      const messageTs = event.message_ts;
      // Slack uses an opaque message_ts for links in the composer.
      const validAddress =
        event.source === "composer"
          ? channel === "COMPOSER" &&
            typeof messageTs === "string" &&
            /^[A-Za-z0-9-]{1,255}$/u.test(messageTs)
          : slackId(channel) && timestamp(messageTs);
      if (!validAddress || !slackId(event.user) || !Array.isArray(event.links))
        return ack();
      const links = event.links
        .map((link) => link?.url)
        .filter((url): url is string => typeof url === "string")
        .slice(0, 5);
      return {
        id: eventKey,
        payload: {
          kind: "unfurl",
          team,
          user: event.user,
          channel,
          ts: messageTs,
          links,
        },
      };
    }
    case "app_mention":
    case "message":
      break;
    default:
      return ack();
  }

  if (
    event.bot_id ||
    (bot && event.user === bot) ||
    (event.subtype && event.subtype !== "file_share")
  )
    return ack();
  if (
    !slackId(event.user) ||
    !slackId(event.channel) ||
    !timestamp(event.ts) ||
    (event.thread_ts != null && !timestamp(event.thread_ts)) ||
    typeof (event.text ?? "") !== "string"
  )
    return invalid("message_fields");
  const channel = event.channel;
  const text = String(event.text ?? "");
  const channelType =
    typeof event.channel_type === "string"
      ? event.channel_type
      : channel.startsWith("D")
        ? "im"
        : "channel";
  const root = event.thread_ts ?? event.ts;
  const key = sessionKey(team, channel, root);
  const turn: Job = {
    // One turn per message: an app_mention and its message event collapse here.
    id: `${team}:turn:${channel}:${event.ts}`,
    payload: {
      kind: "turn",
      team,
      channel,
      channelType,
      user: event.user,
      ts: event.ts,
      root,
      text,
      files: fileSummary(event.files),
      botUser: bot,
    },
  };
  const mentionsBot = bot ? text.includes(`<@${bot}>`) : false;
  const addressedElsewhere = /^\s*<@([A-Z0-9]+)>/.exec(text);
  return async () => {
    const { db } = await getRuntime();
    const known = await hasSession(db, key);
    if (stopWords.test(text.replace(/<@[A-Z0-9]+>/g, "")) && known) {
      const actor = await identify(config, team, String(event.user));
      if (actor)
        await stopSession(db, key, {
          actorId: actor.id,
          before: Number(event.ts),
        });
      return ack();
    }
    if (event.type === "app_mention" || channelType === "im") return turn;
    // In channels, a reply continues a thread Zack is already part of.
    if (
      event.thread_ts &&
      known &&
      !mentionsBot &&
      !(addressedElsewhere && addressedElsewhere[1] !== bot)
    )
      return turn;
    return undefined;
  };
}

function interactionPlan(
  config: SlackConfig,
  body: Record<string, unknown>,
): Plan {
  const slackUser = body.user as
    | { id?: unknown; team_id?: unknown }
    | undefined;
  const installedTeam =
    body.type === "view_submission"
      ? (body.view as { app_installed_team_id?: unknown } | undefined)
          ?.app_installed_team_id
      : undefined;
  const team =
    installedTeam ??
    body.context_team_id ??
    (body.team === null
      ? slackUser?.team_id
      : (body.team as { id?: unknown } | undefined)?.id);
  const user = slackUser?.id;
  if (!slackId(team)) return invalid("interaction_team_id");
  if (!slackId(user)) return invalid("interaction_user_id");
  if (config.teamId && config.teamId !== team)
    return new Response(null, { status: 403 });
  if (config.appId && body.api_app_id && config.appId !== body.api_app_id)
    return new Response(null, { status: 403 });

  if (body.type === "block_actions") {
    const action = (body.actions as Record<string, unknown>[] | undefined)?.[0];
    const actionId = action?.action_id;
    if (
      typeof actionId !== "string" ||
      !actionId.startsWith("zack:") ||
      actionId === "zack:choices" ||
      actionId === "zack:open" ||
      actionId === "zack:link"
    )
      return ack();
    const container = (body.container ?? {}) as Record<string, unknown>;
    const message = body.message as
      | { blocks?: unknown[]; thread_ts?: string }
      | undefined;
    const stamp = String(action?.action_ts ?? body.trigger_id ?? "");
    const channel =
      (container.channel_id as string | undefined) ??
      (body.channel as { id?: string } | undefined)?.id;
    if (actionId === "zack:view") {
      const trigger = body.trigger_id;
      const value = String(action?.value ?? "");
      if (typeof trigger !== "string") return invalid("interaction_trigger_id");
      return async () => {
        // A modal must open within the request; identity comes first.
        const actor = await identify(config, team, user);
        if (actor)
          await openActionView(await getRuntime(), config, {
            triggerId: trigger,
            actor,
            action: value,
            channel: slackId(channel) ? channel : undefined,
            messageTs: timestamp(container.message_ts)
              ? container.message_ts
              : undefined,
            threadTs: timestamp(message?.thread_ts)
              ? message.thread_ts
              : undefined,
          });
        return ack();
      };
    }
    let selections: string[] | undefined;
    if (actionId === "zack:submit-choices") {
      const state = body.state as
        | {
            values?: Record<
              string,
              Record<string, { selected_options?: { value?: unknown }[] }>
            >;
          }
        | undefined;
      const chosen =
        state?.values?.[String(action?.block_id)]?.["zack:choices"]
          ?.selected_options;
      selections = Array.isArray(chosen)
        ? chosen
            .flatMap((item) =>
              typeof item.value === "string" && item.value.length <= 120
                ? [item.value]
                : [],
            )
            .slice(0, 4)
        : [];
    }
    return {
      // Dedupe per click; the action row itself only runs once anyway.
      id: `${team}:action:${user}:${stamp}`,
      payload: {
        kind: "action",
        team,
        user,
        actionId,
        selections,
        value: String(action?.value ?? ""),
        channel,
        messageTs: container.message_ts,
        ephemeral: !!container.is_ephemeral,
        responseUrl: body.response_url,
        blocks: message?.blocks,
        view: container.type === "view",
      },
    };
  }

  if (body.type === "message_action" && body.callback_id === "zack_task") {
    const message = (body.message ?? {}) as {
      text?: string;
      ts?: string;
      user?: string;
    };
    const channel = (body.channel as { id?: string } | undefined)?.id;
    const trigger = body.trigger_id;
    if (typeof trigger !== "string") return invalid("interaction_trigger_id");
    return async () => {
      const runtime = await getRuntime();
      // Team and project choices are only for mapped people.
      if (!(await identify(config, team, user))) {
        if (slackId(channel))
          await slackClient(config)
            .ephemeral({ channel, user, text: unmappedHint })
            .catch(() => undefined);
        return ack();
      }
      await openTaskModal(runtime, config, {
        triggerId: trigger,
        channel,
        ts: message.ts,
        text: message.text ?? "",
        own: message.user === user,
      });
      return ack();
    };
  }

  if (body.type === "view_submission") {
    const view = (body.view ?? {}) as {
      id?: string;
      callback_id?: string;
      private_metadata?: string;
      state?: {
        values?: Record<
          string,
          Record<
            string,
            { value?: string; selected_option?: { value?: string } }
          >
        >;
      };
    };
    if (
      view.callback_id === "zack_action_view" &&
      typeof view.id === "string"
    ) {
      // Approving from "Ganz ansehen" is the same click as on the card.
      let meta: {
        action?: string;
        channel?: string;
        ts?: string;
        thread?: string;
      } = {};
      try {
        meta = JSON.parse(view.private_metadata ?? "{}");
      } catch {
        return ack();
      }
      if (typeof meta.action !== "string") return ack();
      return {
        id: `${team}:action:${user}:view:${view.id}`,
        payload: {
          kind: "action",
          team,
          user,
          actionId: "zack:yes",
          value: meta.action,
          channel: slackId(meta.channel) ? meta.channel : undefined,
          messageTs: timestamp(meta.ts) ? meta.ts : undefined,
          threadTs: timestamp(meta.thread) ? meta.thread : undefined,
        },
      };
    }
    if (view.callback_id !== "zack_task_modal" || typeof view.id !== "string")
      return ack();
    const values = view.state?.values ?? {};
    const field = (block: string) =>
      values[block]?.v?.value ?? values[block]?.v?.selected_option?.value;
    const title = field("title")?.trim();
    if (!title)
      return Response.json({
        response_action: "errors",
        errors: { title: "Ein Titel fehlt." },
      });
    let meta: { channel?: string; ts?: string; pre?: string[] } = {};
    try {
      meta = JSON.parse(view.private_metadata ?? "{}");
    } catch {
      meta = {};
    }
    const text = field("body")?.trim();
    // Text kept as it came from someone else's message is not the person's own.
    const kept = Array.isArray(meta.pre) ? meta.pre : [];
    const imported =
      kept.includes(fingerprint(title)) ||
      (!!text && kept.includes(fingerprint(text)));
    return {
      id: `${team}:submit:${view.id}`,
      payload: {
        kind: "submit",
        team,
        user,
        channel: slackId(meta.channel) ? meta.channel : undefined,
        messageTs: timestamp(meta.ts) ? meta.ts : undefined,
        title,
        body: text,
        assignee: field("assignee"),
        project: field("project"),
        imported,
      },
    };
  }
  return ack();
}

export async function receiveSlack(
  request: Request,
  mode: "events" | "commands" | "interactions",
) {
  const config = slackConfig();
  if (!config) return new Response(null, { status: 404 });
  const raw = await readBytes(request);
  if (!raw) return new Response(null, { status: 413 });
  if (!verifySlackSignature(request.headers, raw, config.signingSecret))
    return new Response(null, { status: 401 });

  if (mode === "events") {
    let envelope: SlackEnvelope;
    try {
      envelope = JSON.parse(raw.toString("utf8"));
    } catch {
      return invalid("event_json");
    }
    if (!envelope || typeof envelope !== "object" || Array.isArray(envelope))
      return invalid("event_envelope");
    if (envelope.type === "url_verification")
      return typeof envelope.challenge === "string"
        ? Response.json({ challenge: envelope.challenge })
        : invalid("challenge");
    if (envelope.type !== "event_callback") return ack();
    // Slack supplies the receiving workspace for shared-channel deliveries.
    const team = envelope.context_team_id ?? envelope.team_id;
    if (!slackId(team)) return invalid("event_team_id");
    if (
      (config.teamId && config.teamId !== team) ||
      (config.appId && config.appId !== envelope.api_app_id)
    )
      return new Response(null, { status: 403 });
    const plan = eventPlan(config, envelope, team);
    return plan ? settle(config, plan) : ack();
  }

  const form = new URLSearchParams(raw.toString("utf8"));
  if (mode === "interactions") {
    let body: Record<string, unknown>;
    try {
      body = JSON.parse(form.get("payload") ?? "");
    } catch {
      return invalid("interaction_json");
    }
    if (!body || typeof body !== "object" || Array.isArray(body))
      return invalid("interaction_payload");
    return settle(config, interactionPlan(config, body));
  }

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
    return invalid("command_fields");
  if (
    (config.teamId && config.teamId !== team) ||
    (config.appId && config.appId !== form.get("api_app_id"))
  )
    return new Response(null, { status: 403 });
  const text = form.get("text")?.trim();
  if (!text)
    return Response.json({
      response_type: "ephemeral",
      text: "So geht’s: /zack Angebot prüfen · /zack hilfe",
    });
  return settle(config, {
    id: `${team}:command:${trigger}`,
    payload: {
      kind: "command",
      team,
      user,
      channel,
      text,
      responseUrl: form.get("response_url") ?? undefined,
    },
  });
}
