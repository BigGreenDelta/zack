/**
 * A run's pointers into requests and signals. They stay on the server:
 * run operations and history leave them out, and run.continue hands out
 * only the answer it checked (resumeReadable).
 */
export const internalRunFields = [
  "resumeAnswer",
  "waitingRequestId",
  "resumeSignalCursor",
  "listenAfter",
] as const;

type Internal = (typeof internalRunFields)[number];
export type PublicRun<T> =
  T extends Partial<Record<Internal, unknown>> ? Omit<T, Internal> : T;

export function publicRun<T>(row: T): PublicRun<T> {
  if (!row || typeof row !== "object") return row as PublicRun<T>;
  const rest = { ...row } as Record<string, unknown>;
  for (const field of internalRunFields) delete rest[field];
  return rest as PublicRun<T>;
}
