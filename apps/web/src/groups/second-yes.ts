import type { ErrorCode, ErrorDetails } from "@zack/core";

/** Asks the person whether these projects may open; set by OpenProjects.tsx. */
let ask: ((question: Question) => Promise<boolean>) | undefined;
type Question = {
  projects: string[];
  /** The projects stay closed; only something in them moves out. */
  content: boolean;
};

export function askWith(next: typeof ask) {
  ask = next;
  return () => {
    if (ask === next) ask = undefined;
  };
}

const wantsYes = (error?: ErrorDetails) =>
  !!error?.next?.some((call) => call.input.openToEveryone === true);

/** The person was asked and kept the project closed: nothing to report. */
export const saidNo = (error: Error & { details?: ErrorDetails }) =>
  wantsYes(error.details);

/**
 * The server refuses a write that would make a closed project visible to
 * everyone, or content of one, and names the projects. True when the person said yes to that, so
 * the call may be repeated with `openToEveryone`.
 */
export async function secondYes(
  error: { code: ErrorCode } & ErrorDetails,
): Promise<boolean> {
  if (error.code !== "conflict" || !wantsYes(error) || !ask) return false;
  const blockers = error.blockers ?? [];
  return ask({
    projects: blockers.flatMap((blocker) => blocker.examples),
    content: blockers.every(({ kind }) => kind.includes("content")),
  });
}
