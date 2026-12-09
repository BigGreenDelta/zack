import {
  type Extractor,
  isAreaOn,
  type MeetingArrival,
  receiveMeeting,
  schema,
} from "@zack/core";
import { and, desc, eq } from "drizzle-orm";
import {
  SlackApiError,
  type SlackClient,
  type SlackUser,
  slackClient,
} from "./client";
import type { SlackConfig } from "./config";
import type { Runtime } from "./conversation";
import { createUserLookup } from "./identity";
import { RetryLater } from "./outbox";

/**
 * Slack huddles. Slack posts a `huddle_thread` message whose `room` lists
 * who took part; when AI notes run, the notes (with the transcript, where
 * the admin allows it) arrive as a canvas in that thread. Zack reads the
 * canvas with `canvases.getContent`. There is no public transcript API.
 * Huddles in DMs are invisible to a bot: sharing the notes canvas with Zack
 * in a DM brings them in.
 */
export type HuddleRoom = {
  id?: string;
  name?: string;
  date_start?: number;
  date_end?: number;
  has_ended?: boolean;
  participants?: string[];
  participant_history?: string[];
  created_by?: string;
  attached_file_ids?: string[];
};
export type HuddlePayload = {
  kind: "huddle";
  team: string;
  channel: string;
  root: string;
  room?: HuddleRoom;
};
export type HuddleSharePayload = {
  kind: "huddle_share";
  team: string;
  channel: string;
  user: string;
  ts: string;
  files: string[];
};

/** How long Zack looks for the notes canvas after a huddle ends. */
const notesWindowSeconds = 30 * 60;
const nudge =
  "Zack wertet dieses Huddle aus, wenn KI-Notizen laufen: im Huddle „KI-Notizen“ starten. Für jedes Huddle hier: Kanalname → Einstellungen → „KI-Notizen für jedes Huddle automatisch starten“.";

export const isCanvas = (file: { filetype?: unknown; pretty_type?: unknown }) =>
  file.filetype === "canvas" ||
  file.filetype === "quip" ||
  file.pretty_type === "Canvas";

/** Connected, and the Meetings area is on: otherwise nothing is read or sent. */
async function connection(runtime: Runtime) {
  if (!(await isAreaOn(runtime.db, "meetings"))) return undefined;
  const [row] = await runtime.db
    .select()
    .from(schema.meetingConnection)
    .where(eq(schema.meetingConnection.provider, "slack"));
  return row?.enabled ? row : undefined;
}

async function report(runtime: Runtime, problem: string | null) {
  await runtime.db
    .update(schema.meetingConnection)
    .set({ problem, checkedAt: new Date().toISOString() })
    .where(eq(schema.meetingConnection.provider, "slack"));
}

function scopeProblem(error: unknown) {
  if (!(error instanceof SlackApiError)) return undefined;
  if (error.code === "missing_scope" || error.code === "no_permission")
    return "Zack fehlen Slack-Rechte für Huddles (canvases:read, channels:read): Manifest aktualisieren und die App neu installieren (Schritt 1 und 2).";
  if (error.code === "canvas_disabled_user_team")
    return "Canvases sind in diesem Slack ausgeschaltet; ohne sie gibt es keine Huddle-Notizen.";
  return undefined;
}

async function canvasText(client: SlackClient, id: string) {
  try {
    const { content } = await client.call<{ content: string }>(
      "canvases.getContent",
      { canvas_id: id, content_type: "markdown" },
    );
    return content;
  } catch (error) {
    // Not visible to Zack (yet): the notes are still being written or private.
    if (error instanceof SlackApiError && error.code === "canvas_not_found")
      return undefined;
    throw error;
  }
}

async function people(
  client: SlackClient,
  team: string,
  ids: string[],
): Promise<{
  participants: MeetingArrival["participants"];
  /** Someone could not be looked up: the audience is not known in full. */
  incomplete: boolean;
}> {
  const result: MeetingArrival["participants"] = [];
  let incomplete = ids.length > 50;
  for (const id of [...new Set(ids)].slice(0, 50)) {
    const user = (await client.user(id).catch(() => undefined)) as
      | (SlackUser & { is_restricted?: boolean; is_ultra_restricted?: boolean })
      | undefined;
    if (!user) incomplete = true;
    if (!user || user.is_bot) continue;
    const external =
      !!user.is_stranger ||
      !!user.is_restricted ||
      !!user.is_ultra_restricted ||
      (!!user.team_id && user.team_id !== team);
    result.push({
      name:
        user.profile?.real_name ||
        user.real_name ||
        user.profile?.display_name ||
        "Unbekannt",
      slackUserId: id,
      ...(user.profile?.email && !external
        ? { email: user.profile.email.toLowerCase() }
        : {}),
      ...(external ? { external: true } : {}),
    });
  }
  return { participants: result, incomplete };
}

/** The channel's name, and whether only its members may see what happens there. */
async function channelInfo(client: SlackClient, channel: string) {
  try {
    const { channel: info } = await client.call<{
      channel: {
        name?: string;
        is_im?: boolean;
        is_mpim?: boolean;
        is_private?: boolean;
      };
    }>("conversations.info", { channel });
    const restricted = !!(info.is_im || info.is_mpim || info.is_private);
    if (info.is_mpim) return { title: "Gruppen-Huddle", restricted };
    return {
      title: info.name ? `Huddle in #${info.name}` : "Huddle",
      restricted,
    };
  } catch (error) {
    if (scopeProblem(error)) throw error;
    // Unknown channel: when in doubt, only the participants.
    return { title: "Huddle", restricted: true };
  }
}

/** A huddle started or ended in a channel Zack is in. */
export async function runHuddle(
  runtime: Runtime,
  config: SlackConfig,
  payload: HuddlePayload,
  extractor?: Extractor,
) {
  const linked = await connection(runtime);
  if (!linked) return;
  const client = slackClient(config);
  const externalId = `${payload.channel}:${payload.root}`;
  const [known] = await runtime.db
    .select()
    .from(schema.meeting)
    .where(
      and(
        eq(schema.meeting.provider, "slack"),
        eq(schema.meeting.externalId, externalId),
      ),
    );
  const room = payload.room ?? (known?.meta.room as HuddleRoom | undefined);
  if (!room) return;
  try {
    if (!room.has_ended) {
      await nudgeCreator(runtime, client, payload.channel, room);
      return;
    }
    const replies = await client
      .thread(payload.channel, payload.root)
      .catch(() => []);
    const canvases = new Set(room.attached_file_ids ?? []);
    for (const message of replies)
      for (const file of message.files ?? [])
        if (isCanvas(file as { filetype?: unknown })) canvases.add(file.id);
    const documents: MeetingArrival["documents"] = [];
    for (const id of canvases) {
      const text = await canvasText(client, id);
      if (text?.trim()) documents.push({ name: id, kind: "notes", text });
    }
    const ended = room.date_end ?? Date.now() / 1000;
    const waiting =
      !documents.length && Date.now() / 1000 - ended < notesWindowSeconds;
    const channel = await channelInfo(client, payload.channel);
    const title = room.name?.trim() || channel.title;
    const { participants, incomplete } = await people(
      client,
      payload.team,
      room.participant_history ?? room.participants ?? [],
    );
    const now = new Date();
    await receiveMeeting(
      { db: runtime.db, bus: runtime.bus, now, extractor },
      {
        provider: "slack",
        externalId,
        series: { key: payload.channel, title },
        title,
        startedAt: new Date((room.date_start ?? ended) * 1000).toISOString(),
        endedAt: new Date(ended * 1000).toISOString(),
        participants,
        restricted: channel.restricted || incomplete,
        connection: String(linked.config.connectedAt ?? ""),
        documents,
        pending: waiting ? 1 : 0,
        meta: { room, channel: payload.channel },
      },
    );
    await report(runtime, null);
    // The notes canvas follows the end of the huddle by a minute or two.
    if (waiting) throw new RetryLater(90);
  } catch (error) {
    const problem = scopeProblem(error);
    if (!problem) throw error;
    await report(runtime, problem);
  }
}

/**
 * A short hint to whoever started a huddle, only when this channel's last
 * huddle came without notes (or this is the first one Zack sees).
 */
async function nudgeCreator(
  runtime: Runtime,
  client: SlackClient,
  channel: string,
  room: HuddleRoom,
) {
  if (!room.created_by) return;
  const [series] = await runtime.db
    .select({ id: schema.meetingSeries.id })
    .from(schema.meetingSeries)
    .where(
      and(
        eq(schema.meetingSeries.provider, "slack"),
        eq(schema.meetingSeries.key, channel),
      ),
    );
  const [last] = series
    ? await runtime.db
        .select({ state: schema.meeting.state })
        .from(schema.meeting)
        .where(eq(schema.meeting.seriesId, series.id))
        .orderBy(desc(schema.meeting.startedAt))
        .limit(1)
    : [];
  if (last && last.state !== "empty") return;
  await client
    .ephemeral({ channel, user: room.created_by, text: nudge })
    .catch(() => undefined);
}

/**
 * Someone shared a canvas with Zack in a DM: notes of a DM huddle (or any
 * meeting notes). Only the sharer is verified: names in the canvas text are
 * text, not access, so the meeting stays with the person who shared it.
 */
export async function runHuddleShare(
  runtime: Runtime,
  config: SlackConfig,
  payload: HuddleSharePayload,
  extractor?: Extractor,
) {
  const client = slackClient(config);
  const reply = (text: string) =>
    client.post({ channel: payload.channel, text }).catch(() => undefined);
  const linked = await connection(runtime);
  if (!linked) {
    await reply(
      "Huddle-Notizen sind in Zack nicht eingeschaltet (Einstellungen → Meetings).",
    );
    return;
  }
  const lookup = createUserLookup(runtime.db, client, config, payload.team);
  const { actor } = await lookup(payload.user).catch(() => ({
    actor: undefined,
  }));
  if (!actor) return;
  for (const id of payload.files.slice(0, 3)) {
    let text: string | undefined;
    try {
      text = await canvasText(client, id);
    } catch (error) {
      const problem = scopeProblem(error);
      if (!problem) throw error;
      await report(runtime, problem);
      await reply(problem);
      return;
    }
    if (!text?.trim()) {
      await reply(
        "Ich kann dieses Canvas nicht lesen. Teile es mit mir (Zack) und schick es noch einmal.",
      );
      continue;
    }
    const heading = /^#\s+(.+)$/mu.exec(text)?.[1]?.trim();
    const sharedAt = new Date(Number(payload.ts) * 1000);
    const title = (heading || "Huddle-Notizen").slice(0, 200);
    const { participants } = await people(client, payload.team, [payload.user]);
    await receiveMeeting(
      { db: runtime.db, bus: runtime.bus, now: new Date(), extractor },
      {
        provider: "slack",
        externalId: `canvas:${id}`,
        title,
        startedAt: sharedAt.toISOString(),
        endedAt: sharedAt.toISOString(),
        participants,
        // A DM share: only the sharer Slack confirmed, never the workspace.
        restricted: true,
        connection: String(linked.config.connectedAt ?? ""),
        documents: [{ name: id, kind: "notes", text }],
        pending: 0,
        meta: { sharedBy: actor.id, channel: payload.channel },
      },
    );
    await reply(
      `Danke, ich werte „${title}“ aus. Die Karte kommt gleich in deine Zack-Inbox.`,
    );
  }
}
