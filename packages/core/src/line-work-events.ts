import { z } from "zod";
import { type Db, writeTransaction } from "./db/index.ts";
import {
  type LineContext,
  LineError,
  type Listener,
  lineOpen,
} from "./line.ts";
import { countEvent, step } from "./line-events.ts";
import { currentWork, workEnabled, workLinks } from "./line-work.ts";
import { groupStep } from "./line-work-step.ts";

const input = z.discriminatedUnion("kind", [
  z.object({
    instance: z.string(),
    kind: z.literal("state"),
    seq: z.int().positive(),
    runs: z
      .array(
        z.object({
          run: z.guid(),
          startedAt: z.iso.datetime({ offset: true }),
        }),
      )
      .max(2),
  }),
  z.object({
    instance: z.string(),
    kind: z.literal("steps"),
    run: z.guid(),
    steps: z.array(step).min(1).max(8),
  }),
]);
type Event = z.output<typeof input>;
type Steps = Pick<Extract<Event, { kind: "steps" }>, "run" | "steps">;
type Run = { run: string; startedAt: string };
type Emit = (name: string, data: object) => boolean;
export type WorkFeed = {
  workStopCard?: boolean;
  agentId: string;
  agent: { handle: string; name: string };
  links: () => void;
  seq: number;
  state?: { runs: Run[]; until: number };
  timer?: ReturnType<typeof setTimeout>;
  control: (send: (db: Db, emit: Emit) => Promise<boolean>) => Promise<boolean>;
};
export type WorkForward = (feed: WorkFeed, steps?: Steps) => Promise<boolean>;

const current = (feed: WorkFeed) =>
  lineOpen.agents.get(feed.agentId)?.work?.events === feed;

async function running(db: Db, agent: string, runs: Run[]) {
  const live: (Run & {
    link: string;
    group: string;
    thread: string | null;
    ref: string | null;
  })[] = [];
  for (const { run, startedAt } of runs) {
    const row = await currentWork(db, run, agent);
    if (!row || row.done || row.answer || live.some((one) => one.run === run))
      continue;
    const { link, group, thread, ref } = row;
    live.push({ run, link, group, thread, ref, startedAt });
  }
  return live;
}

export async function workProgress(
  ctx: LineContext,
  { agent }: Listener,
  verify: (db: Db) => Promise<void>,
  feed: WorkFeed | undefined,
  body: unknown,
) {
  const parsed = input.safeParse(body);
  if (!parsed.success) throw new LineError("input", "Invalid work event.");
  const event = parsed.data;
  const open = lineOpen.agents.get(agent.id);
  if (
    !feed ||
    !open?.feed ||
    !current(feed) ||
    open.instance !== event.instance ||
    !workEnabled()
  )
    return { sent: false };
  countEvent(open.feed);
  const next = await writeTransaction(ctx.db, async (db) => {
    await verify(db);
    if (!current(feed)) return;
    if (event.kind === "steps") {
      const { state } = feed;
      if (
        !state ||
        state.until <= Date.now() ||
        !state.runs.some(({ run }) => run === event.run)
      )
        return;
      return { run: event.run, steps: event.steps.map(groupStep) };
    }
    if (event.seq <= feed.seq) return;
    const runs = await running(db, agent.id, event.runs);
    if (!current(feed)) return;
    feed.seq = event.seq;
    feed.state = { runs, until: Date.now() + 45_000 };
    clearTimeout(feed.timer);
    if (runs.length) {
      feed.timer = setTimeout(() => {
        if (!current(feed)) return;
        feed.state = { runs: [], until: 0 };
        void lineOpen.bot?.progress?.(feed);
      }, 45_000);
      feed.timer.unref?.();
    }
    return true;
  });
  if (!next) return { sent: false };
  return {
    sent:
      (await lineOpen.bot?.progress?.(
        feed,
        next === true ? undefined : next,
      )) ?? false,
  };
}

/** Recheck the routes inside the bot stream, including on replay. */
export async function showWork(
  db: Db,
  feed: WorkFeed,
  emit: Emit,
  steps?: Steps,
) {
  const open = lineOpen.agents.get(feed.agentId);
  const { state } = feed;
  if (
    !state ||
    !workEnabled() ||
    !open?.work ||
    !current(feed) ||
    !(await open.work.valid(db))
  )
    return false;
  const runs = await running(db, feed.agentId, state.runs);
  // Even an empty snapshot names the agent. Keep unrelated agents private.
  if (!runs.length && !(await workLinks(db, feed.agentId)).length) return false;
  if (!current(feed) || feed.state !== state) return false;
  if (state.until <= Date.now()) runs.length = 0;
  if (steps) {
    const row = runs.find(({ run }) => run === steps.run);
    if (!row) return false;
    const { link, group, thread } = row;
    // With manifests, even a short spoken preview may quote a file or caption.
    const visible = open.work.files
      ? steps.steps.filter((step) => !step.said)
      : steps.steps;
    if (!visible.length) return false;
    return emit("workSteps", { ...steps, steps: visible, link, group, thread });
  }
  return emit("workState", { agent: feed.agent, runs });
}
