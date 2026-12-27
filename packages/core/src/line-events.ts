import { z } from "zod";
import {
  aboutMessage,
  aboutMessages,
  type Chat,
  chatOf,
  type LineContext,
  LineError,
  type Listener,
  lineOpen,
  linkOfChat,
  linkOfMember,
  ownAgents,
} from "./line.ts";
import { type LineChoices, lineChoices } from "./line-model.ts";
import { scrubSecrets } from "./relay.ts";

export const eventsEnabled = () => process.env.ZACK_LINE_EVENTS !== "off";
export const instanceId = /^[A-Za-z0-9_-]{8,64}$/;
const instance = z.string();
const word = z.string().min(1).max(24);
const run = z.string();
const text = z.string().max(120);
const step = z.union([
  z.object({
    name: z.string().min(1).max(48),
    text,
    said: z.never().optional(),
  }),
  z.object({ name: z.literal(""), text, said: z.literal(true) }),
]);

export const agentEventInput = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("state"),
    instance,
    seq: z.int().positive(),
    program: word,
    caps: z.array(word).max(16),
    choices: lineChoices.optional(),
    runs: z
      .array(
        z.object({
          id: run,
          startedAt: z.iso.datetime({ offset: true }),
          taken: z.array(z.guid()).max(32).optional(),
        }),
      )
      .max(8),
  }),
  z.object({
    kind: z.literal("steps"),
    instance,
    run,
    steps: z.array(step).min(1).max(8),
  }),
]);
export type AgentEvent = z.output<typeof agentEventInput>;
export const botEventInput = z.object({
  chat: z.string(),
  linkId: z.string(),
  agent: z.string(),
  kind: z.literal("stop"),
  run: z.string(),
});
export type BotEvent = z.output<typeof botEventInput>;
export type ListenerEvent = Pick<BotEvent, "kind" | "run">;
export type EventResult = { sent: boolean };

type Destination = {
  chat: Chat;
  linkId: string;
  agent: { handle: string; name: string };
};
export type LineState = Destination & {
  program: string;
  caps: string[];
  choices?: LineChoices;
  runs: {
    id: string;
    ref: string | null;
    thread: string | null;
    startedAt: string;
    taken?: string[];
  }[];
};
export type LineSteps = Destination & {
  run: string;
  steps: z.output<typeof step>[];
};

type Steps = Pick<LineSteps, "run" | "steps">;
export type AgentFeed = {
  agentId: string;
  memberId: string;
  recent: number[];
  seq: number;
  state?: Pick<LineState, "linkId" | "program" | "caps" | "choices" | "runs">;
  valid: () => Promise<boolean>;
  stop: (event: ListenerEvent) => boolean;
};
export type Forward = (feed: AgentFeed, steps?: Steps) => Promise<boolean>;

const current = (feed: AgentFeed) =>
  lineOpen.agents.get(feed.agentId)?.feed === feed;
const running = (feed: AgentFeed, run: string) =>
  feed.state?.runs.some(({ id }) => id === run);

export async function agentEvent(
  ctx: LineContext,
  { agent, person }: Listener,
  input: AgentEvent,
  feed?: AgentFeed,
): Promise<EventResult> {
  const open = lineOpen.agents.get(agent.id);
  if (
    !feed ||
    open?.instance !== input.instance ||
    open.feed !== feed ||
    feed.memberId !== person.id
  )
    return { sent: false };
  const now = Date.now();
  feed.recent = feed.recent.filter((at) => now - at < 1000);
  if (feed.recent.length >= 10)
    throw new LineError("slow_down", "Too many events.");
  feed.recent.push(now);

  if (input.kind === "steps") {
    const { run, steps } = input;
    if (!running(feed, run)) return { sent: false };
    const sent = await lineOpen.bot?.forward?.(feed, {
      run,
      steps: steps.map((step) => {
        const text = scrubSecrets(step.text).slice(0, 120);
        return step.said
          ? { ...step, text }
          : { name: scrubSecrets(step.name).slice(0, 48), text };
      }),
    });
    return { sent: sent ?? false };
  }

  const { seq, program, caps } = input;
  if (seq <= feed.seq) return { sent: false };
  const one = await linkOfMember(ctx, person.id);
  if (!one) return { sent: false };
  const runs: LineState["runs"] = [];
  const rows = await aboutMessages(
    ctx.db,
    one,
    input.runs.flatMap(({ id, taken }) => [id, ...(taken ?? [])]),
    agent.id,
  );
  const used = new Set(input.runs.map(({ id }) => id.toLowerCase()));
  for (const { id, startedAt, taken } of input.runs) {
    const about = rows.get(id.toLowerCase());
    if (!about || runs.some((run) => run.id === about.id)) continue;
    const additions = taken?.flatMap((value) => {
      const message = rows.get(value.toLowerCase());
      if (!message || message.thread !== about.thread || used.has(message.id))
        return [];
      used.add(message.id);
      return [message.id];
    });
    runs.push({
      id: about.id,
      ref: about.ref,
      thread: about.thread,
      startedAt,
      ...(additions && { taken: additions }),
    });
  }
  // A newer state or a replacement may have arrived during the reads.
  if (!current(feed) || seq <= feed.seq) return { sent: false };
  feed.seq = seq;
  feed.state = {
    linkId: one.link.id,
    program,
    caps,
    choices: input.choices,
    runs,
  };
  return { sent: (await lineOpen.bot?.forward?.(feed)) ?? false };
}

/** Called inside the bot's ordered stream, including on a reconnect. */
export async function forBot(ctx: LineContext, feed: AgentFeed, steps?: Steps) {
  const { state, memberId, agentId } = feed;
  if (!state || !current(feed)) return;
  const agent = (await ownAgents(ctx.db, memberId)).find(
    (a) => a.id === agentId,
  );
  if (!agent || !(await feed.valid())) return;
  const one = await linkOfMember(ctx, memberId);
  if (
    one?.link.id !== state.linkId ||
    !current(feed) ||
    feed.state !== state ||
    (steps && !running(feed, steps.run))
  )
    return;
  const destination = {
    chat: chatOf(one.link),
    linkId: one.link.id,
    agent: { handle: agent.handle, name: agent.name },
  };
  return steps
    ? { name: "steps", data: { ...destination, ...steps } satisfies LineSteps }
    : { name: "state", data: { ...destination, ...state } satisfies LineState };
}

const unknown = () => new LineError("unknown", "Message not found.");

export async function botEvent(
  ctx: LineContext,
  input: BotEvent,
): Promise<EventResult> {
  const one = await linkOfChat(ctx, { kind: "private", id: input.chat }).catch(
    (error) => {
      if (error instanceof LineError && error.reason === "not_linked")
        throw unknown();
      throw error;
    },
  );
  if (one.link.id !== input.linkId) throw unknown();
  const agent = (await ownAgents(ctx.db, one.member.id)).find(
    (a) => a.handle === input.agent,
  );
  if (!agent) throw unknown();
  const about = await aboutMessage(ctx.db, one, input.run, true, agent.id);
  if (!about) throw unknown();
  const feed = lineOpen.agents.get(agent.id)?.feed;
  if (!feed || feed.memberId !== one.member.id || !(await feed.valid()))
    return { sent: false };
  if ((await linkOfMember(ctx, one.member.id))?.link.id !== one.link.id)
    throw unknown();
  return {
    sent: current(feed) && feed.stop({ kind: "stop", run: about.id }),
  };
}
