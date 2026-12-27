import type { Step } from "./line-steps.ts";

type Run = { id: string; startedAt: string };

type Options = {
  instance: string;
  program: "claude" | "codex";
  runs: () => Run[];
  post: (body: object, signal: AbortSignal) => Promise<void>;
  backoff: (failures: number) => number;
};

/** One stream. Only a snapshot goes on the wire, never a queue of changes. */
export function lineEvents({
  instance,
  program,
  runs,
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
  let batch: { run: string; steps: Step[] } | undefined;
  let sendingSteps = false;
  let nextSteps = 0;
  let stepTimer: ReturnType<typeof setTimeout> | undefined;

  function scheduleSteps() {
    if (!batch || sendingSteps || signal.aborted || stepTimer) return;
    if (!announced.some(({ id }) => id === batch?.run)) return;
    stepTimer = setTimeout(sendSteps, Math.max(0, nextSteps - Date.now()));
  }

  async function sendSteps() {
    stepTimer = undefined;
    if (!batch || signal.aborted) return;
    const sending = batch;
    batch = undefined;
    sendingSteps = true;
    nextSteps = Date.now() + 1000;
    await post({ kind: "steps", instance, ...sending }, signal).catch(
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
    const snapshot = runs();
    if (snapshot.length) heartbeat = setTimeout(now, 15_000);
    try {
      await post(
        {
          kind: "state",
          instance,
          seq: ++seq,
          program,
          caps: [],
          runs: snapshot,
        },
        signal,
      );
      failures = 0;
      announced = snapshot;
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
    if (failures || signal.aborted) return;
    clearTimeout(timer);
    void send();
  }

  return {
    now,
    step(run: string, step: Step) {
      if (signal.aborted) return;
      if (batch?.run !== run) batch = { run, steps: [] };
      batch.steps.push(step);
      if (batch.steps.length > 8) batch.steps.shift();
      scheduleSteps();
    },
    changed() {
      // A batch belongs only to the run that produced it.
      batch = undefined;
      clearTimeout(stepTimer);
      stepTimer = undefined;
      if (!signal.aborted) timer ??= setTimeout(send, 250);
    },
    close() {
      stream.abort();
      clearTimeout(timer);
      clearTimeout(heartbeat);
      clearTimeout(stepTimer);
    },
  };
}
