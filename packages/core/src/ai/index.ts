import { z } from "zod";
import * as s from "../db/schema.ts";
import { OpError } from "../errors.ts";
import { actorRef, body, projectRef, taskRef, title } from "../ops/fields.ts";
import { timelineFields } from "../ops/projects.ts";

export const extractionResultSchema = z.strictObject({
  tasks: z.array(
    z.strictObject({
      title,
      body: body.nullable().optional(),
      assignee: actorRef
        .nullable()
        .optional()
        .describe("Proposed assignee handle."),
      project: projectRef.optional().describe("Proposed project slug."),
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
      evidence: z
        .string()
        .trim()
        .min(1)
        .max(500)
        .describe("A verbatim quote from the source."),
      duplicateOf: taskRef
        .nullable()
        .optional()
        .describe("Existing task covering this work."),
    }),
  ),
  timeline: z.array(z.strictObject(timelineFields)),
  projectStatuses: z
    .array(
      z.strictObject({
        project: projectRef,
        text: z.string().max(600).describe("Short current status."),
      }),
    )
    .optional(),
});
export type ExtractionResult = z.output<typeof extractionResultSchema>;
export type ExtractionInput = {
  source: typeof s.source.$inferSelect;
  openTasks: { num: number; title: string }[];
  projects: {
    slug: string;
    name: string;
    tier: (typeof s.tier.enumValues)[number];
  }[];
  actors: {
    handle: string;
    name: string;
    kind: (typeof s.actorKind.enumValues)[number];
  }[];
};
export interface Extractor {
  extract(input: ExtractionInput): Promise<ExtractionResult>;
}
export class FakeExtractor implements Extractor {
  constructor(private result: ExtractionResult) {}
  async extract() {
    return structuredClone(this.result);
  }
}

let factory: ((env: NodeJS.ProcessEnv) => Extractor) | undefined;
export function registerExtractor(implementation: NonNullable<typeof factory>) {
  factory = implementation;
}
export function createExtractor(env: NodeJS.ProcessEnv): Extractor {
  // Anthropic integration seam: register a factory here or inject an Extractor in OpContext.
  if (factory && env.ANTHROPIC_API_KEY) return factory(env);
  return {
    async extract() {
      throw new OpError(
        "validation",
        "AI not configured.",
        "Set ANTHROPIC_API_KEY and register an extractor.",
      );
    },
  };
}
