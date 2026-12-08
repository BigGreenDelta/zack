import type { z } from "zod";

export type OpKind = "read" | "write" | "destructive";
export type ManifestEntry = {
  name: string;
  summary: string;
  kind: OpKind;
  input: z.core.JSONSchema.JSONSchema;
  cli: { positional?: string[] };
};
export type ErrorCode =
  | "unauthorized"
  | "forbidden"
  | "not_found"
  | "conflict"
  | "validation"
  | "internal";
export type Envelope<T> =
  | { ok: true; data: T; events?: string[] }
  | { ok: false; error: { code: ErrorCode; message: string; hint?: string } };
export type LiveEvent = {
  entity: string;
  id: string;
  op: string;
  actorId: string | null;
  taskId?: string;
};
