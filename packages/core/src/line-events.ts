import { z } from "zod";
import type { Chat } from "./line.ts";

export const eventsEnabled = () => process.env.ZACK_LINE_EVENTS !== "off";
export const instanceId = /^[A-Za-z0-9_-]{8,64}$/;
const instance = z.string().regex(instanceId);
const word = z.string().min(1).max(24);
const run = z.string().max(64);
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
    runs: z
      .array(z.object({ id: run, startedAt: z.iso.datetime({ offset: true }) }))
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
  runs: {
    id: string;
    ref: string | null;
    thread: string | null;
    startedAt: string;
  }[];
};
export type LineSteps = Destination & {
  run: string;
  steps: z.output<typeof step>[];
};
