import { createExtractor, type Extractor } from "../ai/index.ts";
import type { Db } from "../db/index.ts";
import { devExtractor } from "./rehearsal.ts";

/**
 * Every model use of meetings, by job. Nothing here names a model, a price
 * or a budget: the AI core resolves a job to a tier and the newest model,
 * reserves budget and writes the ledger, and plugs in with
 * `registerModelGate`. Until then the default gate only knows whether a
 * key is configured.
 *
 * - `meeting.read`: one structured call per meeting (per 60,000-character
 *   part of a long one) that summarises (≤3 decisions, ≤2 open questions,
 *   the project), extracts tasks with evidence, due date and assignee, and
 *   matches them against open tasks and the last meeting's open tasks.
 *   Input: the transcript and notes (a 60-minute German meeting is about
 *   45,000 characters), the participants, up to 100 open tasks and the
 *   project catalog; output at most 10 tasks and 5 summary lines.
 * - The pre-meeting briefing uses no model: it is built from what Zack
 *   already stores.
 */
export const meetingJobs = {
  read: "meeting.read",
} as const;
export type MeetingJob = (typeof meetingJobs)[keyof typeof meetingJobs];

export type ModelGate = {
  /** Why the job cannot run now (no key, budget spent), as one German sentence. */
  unavailable(db: Db, job: MeetingJob, now: Date): Promise<string | undefined>;
  /** The extractor for the job; the gate's ledger counts what it spends. */
  extractor(job: MeetingJob): Extractor;
};

const defaultGate: ModelGate = {
  async unavailable() {
    return process.env.ANTHROPIC_API_KEY || devExtractor()
      ? undefined
      : "Kein KI-Schlüssel hinterlegt (ANTHROPIC_API_KEY).";
  },
  extractor() {
    return devExtractor() ?? createExtractor(process.env);
  },
};
let gate = defaultGate;

/** The AI core's seam: budget, ledger and model choice per job. */
export function registerModelGate(next: ModelGate | undefined) {
  gate = next ?? defaultGate;
}

/**
 * Runs a meeting job. A test double (or a caller's extractor) skips the
 * key check but not the gate's budget.
 */
export async function meetingModel(
  db: Db,
  job: MeetingJob,
  now: Date,
  given?: Extractor,
): Promise<{ extractor: Extractor } | { reason: string }> {
  const reason = given
    ? await gate
        .unavailable(db, job, now)
        .then((text) => (gate === defaultGate ? undefined : text))
    : await gate.unavailable(db, job, now);
  if (reason) return { reason };
  return { extractor: given ?? gate.extractor(job) };
}
