import type { OpInput } from "@zack/core";
import { op } from "../lib/api";

export type MoveQuestion = {
  /** How many pages would move, archived ones too. */
  pages: number;
  /** The project they would go to, by its slug; null: none. */
  project: string | null;
  /** Everyone in the workspace could read them there. */
  forEveryone: boolean;
};

/** Asks the person; set by MoveQuestion.tsx, which the shell holds. */
let ask: ((question: MoveQuestion) => Promise<boolean>) | undefined;
export function askMoveWith(next: typeof ask) {
  ask = next;
  return () => {
    if (ask === next) ask = undefined;
  };
}

/**
 * Before pages go to another project: if other people can read them there, the
 * person is asked, once, also about the whole tree. Returns the call to make,
 * or null when they said no.
 */
export async function settleMove(
  input: OpInput<"doc.move">,
  project: string | null,
): Promise<OpInput<"doc.move"> | null> {
  const plan = await op("doc.move", { ...input, dryRun: true });
  if (!("readersChange" in plan) || !plan.readersChange || !ask) return input;
  const { pages, forEveryone } = plan;
  if (!(await ask({ pages, project, forEveryone }))) return null;
  // This was the yes that the server would ask for next (second-yes.ts).
  return forEveryone
    ? ({ ...input, openToEveryone: true } as typeof input)
    : input;
}
