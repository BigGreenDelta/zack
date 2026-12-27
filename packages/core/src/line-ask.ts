import { z } from "zod";
import { linePick } from "./line-model.ts";

const thread = z.string().regex(/^[1-9][0-9]{0,18}$/);
const page = z.int().nonnegative();
const session = z.guid();
const name = z
  .string()
  .min(1)
  .max(255)
  .regex(/^(?!\.{1,2}$)[^/\\\p{Cc}]+$/u);
const title = z
  .string()
  .min(1)
  .max(128)
  .refine((s) => !!s.trim());
const base = z.object({
  kind: z.literal("ask"),
  ask: z.guid(),
  thread: thread.optional(),
  /** Sessions of every folder. A lost folder gets a reason of its own. */
  all: z.literal(true).optional(),
});
export const listenerAsk = z.discriminatedUnion("what", [
  base.extend({ what: z.literal("sessions"), page }),
  base.extend({
    what: z.literal("open"),
    session,
    /** The person chose the agent's own folder for it. */
    own: z.literal(true).optional(),
  }),
  base.extend({
    what: z.literal("history"),
    session,
    count: z.int().min(1).max(30),
  }),
  base.extend({
    what: z.literal("rename"),
    session: session.optional(),
    title,
  }),
  base.extend({
    what: z.literal("projects"),
    page,
    parent: z.guid().optional(),
  }),
  base.extend({ what: z.literal("project"), ref: z.guid() }),
  base.extend({ what: z.literal("bind"), thread, ref: z.guid() }),
  base.extend({ what: z.literal("folders"), page }),
  base.extend({ what: z.literal("folder"), name }),
  base.extend({ what: z.literal("status") }),
]);
export type ListenerAsk = z.output<typeof listenerAsk>;

export const listenerReply = z.discriminatedUnion("ok", [
  z.object({
    ok: z.literal(false),
    reason: z.enum(["gone", "busy", "input", "failed", "folder"]),
  }),
  z.object({ ok: z.literal(true), data: z.record(z.string(), z.unknown()) }),
]);
export type ListenerReply = z.output<typeof listenerReply>;

const current = z.literal(true).optional();
const folder = z.string().max(255);
const pagination = { page, pages: page };
const item = z.object({ id: session, title: z.string().max(128), folder });
const project = z.object({
  name,
  ref: z.guid(),
  own: z.literal(true).optional(),
});
const moved = project.extend({ kept: z.literal(true).optional() });
export const replyData = {
  bind: moved,
  project: moved,
  projects: z.object({
    items: z.array(project.extend({ current })).max(20),
    ...pagination,
    selected: project.optional(),
    missing: z.literal(true).optional(),
    truncated: z.literal(true).optional(),
  }),
  sessions: z.object({
    items: z
      .array(
        item.omit({ folder: true }).extend({
          at: z.string().max(64),
          current,
          thread: thread.optional(),
          folder: folder.optional(),
          ref: z.guid().optional(),
          own: z.literal(true).optional(),
          missing: z.literal(true).optional(),
        }),
      )
      .max(6),
    ...pagination,
    total: page,
    folder,
  }),
  open: item,
  history: z.object({
    messages: z
      .array(
        z.object({
          from: z.enum(["person", "agent"]),
          at: z.string().max(64).optional(),
          text: z.string(),
        }),
      )
      .max(30),
  }),
  rename: z.object({ id: session.optional(), title }),
  folders: z.object({
    items: z.array(z.object({ name, current })).max(20),
    ...pagination,
  }),
  folder: z.object({ name }),
  status: z.object({
    folder,
    session: session.optional(),
    title: z.string().max(128).optional(),
    ...linePick,
    running: z.boolean(),
    waiting: page,
  }),
};
