import type { ChainStep } from "./actions";

export class BatchRefusal extends Error {}
export type TaskJob = { num: number; step: () => ChainStep | null };

export async function applyBatch(
  jobs: readonly TaskJob[],
  send: (op: ChainStep) => Promise<{ events: string[] }>,
) {
  const events: string[] = [];
  const changed: number[] = [];
  const failures: { num: number; error: unknown }[] = [];
  for (const { num, step } of jobs) {
    try {
      const op = step();
      const receipt = op && (await send(op));
      if (receipt?.events.length) {
        changed.push(num);
        events.push(...receipt.events);
      }
    } catch (error) {
      failures.push({ num, error });
    }
  }
  return { changed, failures, events };
}
