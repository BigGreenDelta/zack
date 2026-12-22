import { z } from "zod";
import type { ErrorCode, OpKind } from "../contract.ts";
import type { DispatchDeadline } from "../deadline.ts";

export const codeLimits = {
  source: 16 * 1024,
  /** Logs and result together. Callers preview anything past 8 KiB. */
  output: 512 * 1024,
  input: 32 * 1024,
  reply: 512 * 1024,
  heap: 12 * 1024 * 1024,
  stack: 256 * 1024,
  calls: 64,
  wall: 10_000,
  cpu: 150,
  concurrent: 4,
  /** Typed writes in one apply call. */
  writes: 20,
} as const;
/** States the limits so a program can be split before it is retried. */
export const codeTimeout = `Code execution timed out (limits: ${codeLimits.wall / 1000} s in total, ${codeLimits.cpu} ms of script CPU time).`;

export const codeInput = z.object({
  code: z.string().min(1).max(codeLimits.source),
  dryRun: z.boolean().optional(),
});

/** One typed write per entry, run in order; the batch stops at a failure. */
export const applyInput = z.object({
  writes: z
    .array(
      z.object({
        op: z.string().min(1).max(80),
        input: z.record(z.string(), z.unknown()).optional(),
      }),
    )
    .min(1)
    .max(codeLimits.writes),
  idempotencyKey: z.string().trim().min(1).max(160).optional(),
});

export type CodeResult = {
  output: unknown[];
  result?: unknown;
  completed?: { operation: string; events?: string[] }[];
  nextWrite?: { operation: string; input: unknown };
  error?: {
    code: ErrorCode | "program" | "limit" | "unsettled";
    message: string;
    operation?: string;
    mayCommit?: true;
  };
};

export type CodeMethod = {
  name: string;
  kind: OpKind;
  invoke: (
    input: unknown,
    deadline: DispatchDeadline,
  ) => Promise<{ data: unknown; events?: string[] }>;
};

export type CodeProvider = { namespace: string; methods: CodeMethod[] };
export type CodeCatalog = {
  namespace: string;
  methods: Pick<CodeMethod, "name" | "kind">[];
}[];
/** The one program a worker runs, sent once its modules are loaded. */
export type CodeJob = { code: string; dryRun: boolean; catalog: CodeCatalog };
export type CodeCallReply =
  | { outcome: Awaited<ReturnType<CodeMethod["invoke"]>> }
  | { failure: { code: ErrorCode; message: string } };
