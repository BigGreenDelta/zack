import type { ErrorCode, ErrorDetails } from "./contract.ts";

export class OpError extends Error {
  constructor(
    public code: ErrorCode,
    message: string,
    public hint?: string,
    public details?: ErrorDetails,
  ) {
    super(message);
  }
}
export function validation(message: string, hint?: string): never {
  throw new OpError("validation", message, hint);
}
export function maxLengthMessage(limit: number, length: number) {
  return `Use at most ${limit} characters (received ${length})`;
}
export function forbidden(message: string, hint?: string): never {
  throw new OpError("forbidden", message, hint);
}
export function conflict(message: string, hint?: string): never {
  throw new OpError("conflict", message, hint);
}
export function found<T>(value: T | undefined, what: string): T {
  if (value === undefined) throw new OpError("not_found", `${what} not found.`);
  return value;
}

export function operationHint(name: string) {
  return `Read docs.get with {"name":"operations","operation":"${name}"} for the input schema.`;
}
