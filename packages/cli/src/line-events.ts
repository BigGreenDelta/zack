import type { LineApproval } from "@zack/core/line-approval";
import type { LineChoices } from "@zack/core/line-model";
import type { Step } from "./line-steps.ts";

type Run = { id: string; startedAt: string; taken?: string[] };

type Options = {
  instance: string;
  program: "claude" | "codex" | "group";
  followUps?: boolean;
  choices?: LineChoices;
  commands?: string[];
  sessions?: boolean;
  folders?: boolean;
  projects?: boolean;
  runs: () => Run[];
  approvals?: () => LineApproval[];
  post: (body: object, signal: AbortSignal) => Promise<void>;
  backoff: (failures: number) => number;
};

/** One stream. Only a snapshot goes on the wire, never a queue of changes. */
export function lineEvents({
  instance,
  program,
  followUps,
  choices,
  commands = [],
  sessions,
  folders,
  projects,
  runs,
  approvals,
  post,
  backoff,
}: Options) {
  const stream = new AbortController();
  const { signal } = stream;
  let seq = 0;
  let failures = 0;
  let busy = false;
  let pending = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let heartbeat: ReturnType<typeof setTimeout> | undefined;
  let announced: Run[] = [];
  // Keep each cumulative list until a state carrying it gets through.
  const unreported = new Map<string, Run>();
  const drafts = new Map<
    string,
    {
      text?: string;
      next: number;
      busy?: boolean;
      timer?: ReturnType<typeof setTimeout>;
    }
  >();
  function scheduleLive() {
    for (const [run, draft] of drafts) {
      if (
        signal.aborted ||
        draft.busy ||
        !draft.text ||
        draft.timer ||
        !announced.some(({ id }) => id === run)
      )
        continue;
      draft.timer = setTimeout(
        async () => {
          draft.timer = undefined;
          const text = draft.text;
          delete draft.text;
          draft.next = Date.now() + 1000;
          draft.busy = true;
          await post({ kind: "live", instance, run, text }, signal).catch(
            () => undefined,
          );
          draft.busy = false;
          scheduleLive();
        },
        Math.max(0, draft.next - Date.now()),
      );
    }
  }

  function discardLive(run: string) {
    clearTimeout(drafts.get(run)?.timer);
    drafts.delete(run);
  }
  const batches = new Map<string, Step[]>();
  let sendingSteps = false;
  let nextSteps = 0;
  let stepTimer: ReturnType<typeof setTimeout> | undefined;

  function scheduleSteps() {
    if (sendingSteps || signal.aborted || stepTimer) return;
    if (!announced.some(({ id }) => batches.has(id))) return;
    stepTimer = setTimeout(sendSteps, Math.max(0, nextSteps - Date.now()));
  }

  async function sendSteps() {
    stepTimer = undefined;
    if (signal.aborted) return;
    // Oldest batch first. New steps for this run go to the back.
    const run = Array.from(batches.keys()).find((key) =>
      announced.some(({ id }) => id === key),
    );
    if (!run) return;
    const steps = batches.get(run);
    batches.delete(run);
    sendingSteps = true;
    nextSteps = Date.now() + 1000;
    await post({ kind: "steps", instance, run, steps }, signal).catch(
      () => undefined,
    );
    sendingSteps = false;
    scheduleSteps();
  }

  async function send() {
    timer = undefined;
    if (signal.aborted) return;
    if (busy) {
      pending = true;
      return;
    }
    busy = true;
    clearTimeout(heartbeat);
    const active = runs();
    const snapshot = [...active];
    const waiting = approvals?.();
    for (const run of unreported.values()) {
      if (snapshot.length >= 8) break;
      if (!active.some(({ id }) => id === run.id)) snapshot.push(run);
    }
    if (snapshot.length) heartbeat = setTimeout(now, 15_000);
    try {
      await post(
        {
          kind: "state",
          instance,
          seq: ++seq,
          ...(program === "group"
            ? {
                runs: snapshot.map(({ id, startedAt }) => ({
                  run: id,
                  startedAt,
                })),
              }
            : {
                program,
                caps: [
                  "threads",
                  ...(followUps ? ["follow_ups"] : []),
                  ...commands,
                  ...(sessions ? ["sessions"] : []),
                  ...(folders ? ["folders"] : []),
                  ...(folders && projects ? ["projects"] : []),
                ],
                ...(choices && { choices }),
                runs: snapshot,
                ...(waiting?.length && { approvals: waiting }),
              }),
        },
        signal,
      );
      failures = 0;
      announced = snapshot;
      if (!signal.aborted) scheduleLive();
      for (const run of snapshot)
        if (unreported.get(run.id)?.taken?.length === run.taken?.length)
          unreported.delete(run.id);
      // Remove finished runs again, but do not spin when all slots are busy.
      if (snapshot.length > active.length) pending = true;
      scheduleSteps();
    } catch {
      failures += 1;
    }
    busy = false;
    if (signal.aborted) return;
    if (failures) {
      clearTimeout(timer);
      timer = setTimeout(send, backoff(failures));
    } else if (pending) now();
    pending = false;
  }

  function now() {
    for (const run of runs()) {
      if (!run.taken?.length) continue;
      const sent = announced.find(({ id }) => id === run.id);
      if (sent?.taken?.length !== run.taken.length) unreported.set(run.id, run);
    }
    if (failures || signal.aborted) return;
    clearTimeout(timer);
    void send();
  }

  return {
    now,
    live(run: string, text: string) {
      if (signal.aborted || program === "group") return;
      const draft = drafts.get(run) ?? { next: 0 };
      draft.text = text;
      drafts.set(run, draft);
      scheduleLive();
    },
    discardLive,
    step(run: string, step: Step) {
      if (signal.aborted) return;
      const steps = batches.get(run) ?? [];
      steps.push(step);
      if (steps.length > 8) steps.shift();
      batches.set(run, steps);
      scheduleSteps();
    },
    changed() {
      const active = runs();
      for (const run of drafts.keys())
        if (!active.some(({ id }) => id === run)) discardLive(run);
      for (const run of batches.keys())
        if (!active.some(({ id }) => id === run)) batches.delete(run);
      if (!signal.aborted) timer ??= setTimeout(send, 250);
    },
    close() {
      stream.abort();
      for (const run of drafts.keys()) discardLive(run);
      clearTimeout(timer);
      clearTimeout(heartbeat);
      clearTimeout(stepTimer);
    },
  };
}
