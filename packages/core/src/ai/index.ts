import { z } from "zod";
import * as s from "../db/schema.ts";
import { OpError } from "../errors.ts";
import { body, title } from "../ops/fields.ts";
import { timelineFields } from "../ops/projects.ts";
import { AnthropicExtractor, defaultModel } from "./anthropic.ts";

const shortBody = body.max(400).refine((text) => {
  const lines = text
    .split(/\r?\n/u)
    .map((line) => line.trim())
    .filter(Boolean);
  const bullet = /^(?:[-*+•]|\d+[.)])\s/u;
  if (lines.some((line) => bullet.test(line)))
    return lines.length <= 3 && lines.every((line) => bullet.test(line));
  return (
    text
      .trim()
      .split(/[.!?]+(?:\s+|$)/u)
      .filter(Boolean).length <= 2
  );
}, "Use at most two short sentences or three short bullets.");

export const extractionResultSchema = z.strictObject({
  tasks: z.array(
    z.strictObject({
      title: title.max(80),
      body: shortBody.nullable().optional(),
      assignee: z
        .string()
        .nullable()
        .optional()
        .describe("Proposed assignee handle."),
      project: z
        .string()
        .nullable()
        .optional()
        .describe("Proposed project slug."),
      side: z
        .enum(s.side.enumValues)
        .nullable()
        .optional()
        .describe("Proposed product side."),
      weight: z
        .enum(s.weight.enumValues)
        .optional()
        .describe("Proposed weight."),
      priority: z
        .enum(s.priority.enumValues)
        .optional()
        .describe("Proposed priority."),
      assigneeAmbiguous: z.boolean().optional(),
      confidence: z.number().min(0).max(1).optional(),
      evidence: z
        .string()
        .trim()
        .min(1)
        .max(500)
        .describe("A verbatim quote from the source."),
      duplicateOf: z
        .union([z.number(), z.string()])
        .nullable()
        .optional()
        .describe("Existing task covering this work."),
      dueOn: z
        .string()
        .regex(/^\d{4}-\d{2}-\d{2}$/u)
        .nullable()
        .optional()
        .describe("Due date that was said, as YYYY-MM-DD."),
    }),
  ),
  timeline: z.array(
    z.strictObject({
      ...timelineFields,
      title: title.max(100),
      body: body.max(300).nullable().optional(),
      project: z.string().nullable().optional(),
      evidence: z.string().min(1).max(500).optional(),
    }),
  ),
  wins: z
    .array(
      z.strictObject({
        sentence: z
          .string()
          .trim()
          .min(1)
          .max(400)
          .regex(/^[^\r\n]+$/)
          .describe("One concrete proof point."),
        kind: z.enum(s.winKind.enumValues),
        evidence: z
          .string()
          .trim()
          .min(1)
          .max(500)
          .describe("Verbatim quote confirming the proof point."),
        project: z
          .string()
          .nullable()
          .optional()
          .describe("Known project slug, if clear."),
      }),
    )
    .max(5)
    .optional(),
  projectStatuses: z
    .array(
      z.strictObject({
        project: z.string(),
        evidence: z.string().min(1).max(500).optional(),
        text: z
          .string()
          .trim()
          .min(1)
          .max(600)
          .describe("Short current status."),
      }),
    )
    .optional(),
  ideas: z
    .array(
      z.strictObject({
        title: title.max(120),
        summary: z
          .string()
          .trim()
          .max(400)
          .nullable()
          .optional()
          .describe("Optional 1–2 sentences on who has which problem."),
        evidence: z
          .string()
          .trim()
          .min(1)
          .max(500)
          .describe("A verbatim quote from the source."),
        confidence: z.number().min(0).max(1).optional(),
      }),
    )
    .optional(),
  meeting: z
    .strictObject({
      project: z
        .string()
        .nullable()
        .optional()
        .describe("Catalog slug of the project the meeting is mainly about."),
      decisions: z
        .array(
          z.strictObject({
            text: z
              .string()
              .trim()
              .min(1)
              .max(160)
              .describe("The decision, one German line."),
            evidence: z
              .string()
              .trim()
              .min(1)
              .max(500)
              .describe("A verbatim quote from the meeting that takes it."),
          }),
        )
        .max(3)
        .describe("Decisions taken, each with its quote."),
      open: z
        .array(z.string().trim().min(1).max(160))
        .max(2)
        .describe("Questions left open, German, one line each."),
    })
    .optional(),
});
export type ExtractionResult = z.output<typeof extractionResultSchema>;
export type ExtractionInput = {
  source: typeof s.source.$inferSelect;
  uploader: string;
  meetingDate?: string;
  instruction?: string;
  project?: string;
  recentDoneTasks: { num: number; title: string }[];
  openTasks: { num: number; title: string }[];
  projects: {
    slug: string;
    name: string;
    tier: (typeof s.tier.enumValues)[number];
    focus: (typeof s.side.enumValues)[number] | null;
    statusText: string | null;
  }[];
  actors: {
    handle: string;
    name: string;
    kind: (typeof s.actorKind.enumValues)[number];
  }[];
  /** Set for a meeting: who took part, and what the last meeting of the series left open. */
  meeting?: {
    participants: { name: string; handle?: string; external?: boolean }[];
    previousOpen: { num: number; title: string; assignee: string | null }[];
  };
};
export interface Extractor {
  extract(input: ExtractionInput): Promise<ExtractionResult>;
}
export class FakeExtractor implements Extractor {
  readonly inputs: ExtractionInput[] = [];
  constructor(private result: ExtractionResult) {}
  async extract(input: ExtractionInput) {
    this.inputs.push(input);
    return structuredClone(this.result);
  }
}

let factory: ((env: NodeJS.ProcessEnv) => Extractor) | undefined;
export function registerExtractor(implementation: NonNullable<typeof factory>) {
  factory = implementation;
}
export function createExtractor(env: NodeJS.ProcessEnv): Extractor {
  if (env.ANTHROPIC_API_KEY)
    return (
      factory?.(env) ??
      new AnthropicExtractor(
        env.ANTHROPIC_API_KEY,
        env.ZACK_MODEL || defaultModel,
      )
    );
  return {
    async extract() {
      throw new OpError(
        "validation",
        "KI nicht konfiguriert. ANTHROPIC_API_KEY fehlt.",
      );
    },
  };
}
