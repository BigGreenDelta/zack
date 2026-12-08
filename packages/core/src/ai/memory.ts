import { z } from "zod";
import type { Db } from "../db/index.ts";
import type { AiJob } from "./jobs.ts";
import { aiProvider } from "./provider.ts";
import { runJob } from "./run.ts";

// The two server-side model jobs of memory upkeep. Both only ever produce a
// suggestion for a human; the caller writes it after the call, outside the
// workspace write lock. Model choice and budget belong to the shared AI core.

type Page = {
  slug: string;
  title: string;
  standMd: string | null;
  agentNotes: string | null;
};
export type MemoryJobInput = {
  stand_refresh: Page & {
    entries: { id: string; at: string; source: string; text: string }[];
    standMaxChars: number;
  };
  merge_proposal: {
    primary: Page & { bodyMd: string };
    secondary: Page & { bodyMd: string };
    standMaxChars: number;
  };
};
export type MemoryJob = keyof MemoryJobInput;

const output = {
  stand_refresh: z.strictObject({
    standMd: z.string().trim().min(1).max(4000),
    standSources: z.array(z.string().trim().min(1).max(120)).max(30),
    reason: z.string().trim().min(1).max(300),
  }),
  merge_proposal: z.strictObject({
    standMd: z.string().trim().min(1).max(4000),
    reason: z.string().trim().min(1).max(300),
  }),
};
export type MemoryJobOutput = {
  [J in MemoryJob]: z.output<(typeof output)[J]>;
};

/** Runs one job; a test double replaces the provider call. */
export type MemoryModel = <J extends MemoryJob>(
  job: J,
  input: MemoryJobInput[J],
) => Promise<unknown>;

const instructions: Record<MemoryJob, string> = {
  stand_refresh:
    "You maintain one page of a team wiki. Rewrite the page's Stand from its current Stand and its newer history entries, as short, plain German for humans (what is true now, dated where it matters), without IDs, commands or secrets, at most standMaxChars characters. Only state what the data supports. List the entry ids you relied on in standSources.",
  merge_proposal:
    "Two pages of a team wiki describe the same thing. Write one Stand for the primary page that keeps every fact of both, as short, plain German for humans, without IDs, commands or secrets, at most standMaxChars characters. Name both pages in reason.",
};
const jobs: Record<MemoryJob, AiJob> = {
  stand_refresh: "memory.stand",
  merge_proposal: "memory.merge",
};

/** Whether memory can ask a model at all: a test double, or the AI core's provider. */
export function memoryModelAvailable(model: MemoryModel | null | undefined) {
  return model === undefined ? Boolean(aiProvider()) : model !== null;
}

/**
 * The one entry point for memory's model jobs. Returns null when no model is
 * configured, so upkeep hands the work to a connected agent instead; the AI
 * core throws when its budget or provider fails, and upkeep does the same.
 * The reply is validated before anyone writes it.
 */
export async function runMemoryJob<J extends MemoryJob>(
  db: Db,
  job: J,
  input: MemoryJobInput[J],
  model?: MemoryModel | null,
): Promise<MemoryJobOutput[J] | null> {
  if (model === null) return null;
  // One schema per job; the union of both is narrowed back by the job key.
  const schema = output[job] as unknown as z.ZodType<MemoryJobOutput[J]>;
  const reply = model
    ? schema.parse(await model(job, input))
    : // Model choice, budget and the ledger belong to the shared AI core.
      (
        await runJob({ db }, jobs[job], {
          instructions: instructions[job],
          data: input,
          schema,
        })
      ).value;
  if (Array.from(reply.standMd).length > input.standMaxChars)
    throw new Error("The model's Stand is longer than allowed.");
  return reply;
}
