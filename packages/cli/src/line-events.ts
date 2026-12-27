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
    changed() {
      if (!signal.aborted) timer ??= setTimeout(send, 250);
    },
    close() {
      stream.abort();
      clearTimeout(timer);
      clearTimeout(heartbeat);
    },
  };
}
