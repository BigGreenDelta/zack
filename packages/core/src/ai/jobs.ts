import type { AiTierName } from "../db/schema.ts";

export type AiTier = AiTierName;
export type Effort = "low" | "medium" | "high";

/**
 * Every background job that may call a language model, with the tier it
 * needs. Callers name a job, never a model. The tier per job is chosen by
 * measurement (packages/core/eval/ai-eval.ts, results in docs/ai.md): the cheapest tier
 * that does the job well.
 */
export type AiJobSpec = {
  tier: AiTier;
  /** German, for the Agents page and `ai.settings`. */
  label: string;
  effort: Effort;
  /** Output cap per call. */
  maxTokens: number;
  /** Why the job is not on the fast tier, when it is not. */
  why?: string;
};

export const aiJobs = {
  "source.extract": {
    tier: "balanced",
    label: "Transkripte und Threads zu Entwürfen",
    effort: "low",
    maxTokens: 8_000,
    why: "Same tasks found as Haiku, but decisions for the timeline: 2-3 of 3 and 3-4 of 6 against 1 of 3 and 1-2 of 6; faster on 90 minutes (13 s against 28-56 s). About 0.04 USD per 30-minute meeting.",
  },
  "source.voice": {
    tier: "fast",
    label: "Sprachnotizen zu Aufgabentext",
    effort: "low",
    maxTokens: 1_500,
  },
  "agent.chat": {
    tier: "balanced",
    label: "Slack-Agent",
    effort: "low",
    maxTokens: 4_000,
    why: "Writes on the board over several tool steps. The eval only checks the first tool choice (Haiku and Sonnet both 6 of 6), so the agent stays on Sonnet until a multi-step eval shows Haiku is enough.",
  },
  "agent.authorize": {
    tier: "fast",
    label: "Slack: was die Nachricht wörtlich erlaubt",
    effort: "low",
    maxTokens: 1_000,
  },
  "memory.stand": {
    tier: "fast",
    label: "Wiki: Stand einer Seite auffrischen",
    effort: "low",
    maxTokens: 3_000,
  },
  "memory.merge": {
    tier: "fast",
    label: "Wiki: Zusammenlegen vorschlagen",
    effort: "low",
    maxTokens: 3_000,
  },
  "memory.check": {
    tier: "balanced",
    label: "Wiki: Fakten gegen Quellen prüfen",
    effort: "low",
    maxTokens: 3_000,
    why: "Not measured yet. Its correction is applied without a person, so it starts on the tier that writes timeline decisions until an eval shows the fast tier quotes the deciding source as reliably.",
  },
  "memory.playbook": {
    tier: "fast",
    label: "Wiki: Playbook übernehmen",
    effort: "low",
    maxTokens: 3_000,
  },
  "memory.intake": {
    tier: "fast",
    label: "Wiki: Altwissen einsortieren",
    effort: "low",
    maxTokens: 4_000,
  },
  "meeting.summary": {
    tier: "fast",
    label: "Meetings: Zusammenfassung",
    effort: "low",
    maxTokens: 2_000,
  },
  "meeting.extract": {
    tier: "balanced",
    label: "Meetings: Aufgaben herausziehen",
    effort: "low",
    maxTokens: 8_000,
    why: "The same work as source.extract.",
  },
  "meeting.match": {
    tier: "fast",
    label: "Meetings: mit offenen Aufgaben abgleichen",
    effort: "low",
    maxTokens: 2_000,
  },
  "meeting.briefing": {
    tier: "fast",
    label: "Meetings: Briefing vorab",
    effort: "low",
    maxTokens: 2_000,
  },
} as const satisfies Record<string, AiJobSpec>;

export type AiJob = keyof typeof aiJobs;
export const jobSpec = (job: AiJob): AiJobSpec => aiJobs[job];
