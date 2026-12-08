import { z } from "zod";
import type { Extractor } from "../ai/index.ts";
import type { MemoryModel } from "../ai/memory.ts";
import type { Transcriber } from "../ai/transcribe.ts";
import type { ManifestEntry, OpKind } from "../contract.ts";
import type { Db } from "../db/index.ts";
import type { actor, via } from "../db/schema.ts";
import type { DispatchDeadline } from "../deadline.ts";
import type { Audit, EventBus } from "../events.ts";

import type { Mailer } from "../mail.ts";
import type { PushService } from "../push.ts";

export type Actor = typeof actor.$inferSelect;
export type OpContext = {
  db: Db;
  actor: Actor;
  via: (typeof via.enumValues)[number];
  now: Date;
  clock?: () => Date;
  signal?: AbortSignal;
  revalidate?: () => Promise<void>;
  readonly?: boolean;
  deadline?: DispatchDeadline;
  /** Check credential validity using the transaction that holds the write lock. */
  revalidateCredential?: (db: Db) => Promise<Actor | null>;
  origin?: string;
  /**
   * Set when a person approves a change an agent prepared. The event records
   * it, so the content never counts as the person's own words.
   */
  proposed?: boolean;
  tz?: string;
  bus?: EventBus;
  extractor?: Extractor;
  /** Test double for memory upkeep model jobs; null disables them. */
  memoryModel?: MemoryModel | null;
  push?: PushService;
  mailer?: Mailer;
  transcriber?: Transcriber | null;
  background?: (job: Promise<void>) => void;
  /**
   * Set when the operation runs inside a caller's transaction: live events and
   * background jobs are handed to the caller, which runs them after its own
   * commit (with its own database handle) and drops them on rollback.
   */
  deferred?: ((db: Db) => void)[];
  /**
   * Idempotency key sent by the transport (REST `Idempotency-Key` header);
   * used by idempotent operations when the input carries none.
   */
  idempotencyKey?: string;
};

export type RunContext = OpContext & {
  audit: Audit;
  deletion?: { operation: string; parameters: Record<string, unknown> };
  afterCommit: ((db: Db) => Promise<void>)[];
};
// Described once in the MCP server instructions and the docs rather than on
// every tool, so grouped discovery stays small; idempotency.ts checks it.
export const idempotencyKey = z.string();

/**
 * An operation that accepts the shared optional `idempotencyKey` replays its
 * first result. An operation with its own key field (request.handoff returns
 * the existing hand-over for a reused key) keeps that behaviour.
 */
export const idempotent = (op: { input: z.ZodObject }) => {
  const field = op.input.shape.idempotencyKey;
  return field instanceof z.ZodOptional && field.unwrap() === idempotencyKey;
};

export function defineOp<const N extends string, S extends z.ZodObject, O>(op: {
  name: N;
  summary: string;
  kind: OpKind;
  /** Discovery in grouped MCP. Other adapters always include the operation. */
  mcp?: ManifestEntry["mcp"];
  input: S;
  positional?: string[];
  prepare?: (ctx: RunContext, input: z.output<S>) => Promise<void>;
  handler: (ctx: RunContext, input: z.output<S>) => Promise<O>;
}) {
  const input = op.input;
  return {
    ...op,
    prepareWrite:
      op.prepare &&
      ((ctx: RunContext, raw: unknown) => {
        const parsed = input.parse(raw);
        if (idempotent(op))
          delete (parsed as Record<string, unknown>).idempotencyKey;
        return op.prepare?.(ctx, parsed);
      }),
    run: (ctx: RunContext, raw: unknown) => {
      const parsed = input.parse(raw);
      // The registry consumes the key (see idempotent); handlers never see it.
      if (idempotent(op))
        delete (parsed as Record<string, unknown>).idempotencyKey;
      if (op.kind !== "destructive" || ctx.actor.kind !== "agent")
        return op.handler(ctx, parsed);
      const { dryRun: _dryRun, ...parameters } = parsed;
      return op.handler(
        { ...ctx, deletion: { operation: op.name, parameters } },
        parsed,
      );
    },
  };
}
