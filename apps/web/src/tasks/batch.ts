import type { ChainStep } from "./actions";

/** A refusal translated by the drop target before any operation was sent. */
export class BatchRefusal extends Error {}

/** Keep receipts even when a later operation or another member fails. */
export async function applyBatch(
  jobs: readonly (() => ChainStep[])[],
  send: (op: ChainStep) => Promise<{ events: string[] }>,
) {
  const events: string[] = [];
  const failures: unknown[] = [];
  let changed = 0;
  for (const job of jobs) {
    try {
      const steps = job();
      for (const step of steps) events.push(...(await send(step)).events);
      if (steps.length) changed++;
    } catch (error) {
      failures.push(error);
    }
  }
  return { changed, failures, events };
}
