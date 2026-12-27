import type { AiJob } from "../ai/jobs.ts";
import type { MemoryJob } from "../ai/memory.ts";
import type { chore } from "../db/schema-ours.ts";

export type Chore = typeof chore.$inferSelect;
export type RequestData = {
  system: string;
  schema: Record<string, unknown>;
  // Preserve the exact order of fields and unescaped delimiters for quote checks.
  data: string;
};
export type Subject =
  | {
      kind: "wiki";
      job: MemoryJob;
      day: string;
      notified?: boolean;
      /** Tries of the failed check this one repeats. */
      lost?: number;
      pages: { id: string; updatedAt: string }[];
    }
  | {
      kind: "personal";
      source: string;
      attempt: string;
      person: string;
      part: number;
    }
  | {
      kind: "file";
      source: string;
      person: string;
      /** How many parts are read, and where in the text the next one begins. */
      part: number;
      at: number;
      /** Tries that came to nothing, in earlier parts and before a retry. */
      lost?: number;
      /** What was filed so far: more than one after a day's page limit. */
      imports?: string[];
    };
export type Delegate = (
  job: AiJob,
  request: RequestData,
) => Promise<{ value: unknown; model: string } | null>;
