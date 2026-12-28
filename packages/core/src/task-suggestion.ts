import type { comment, task } from "./db/schema.ts";

type Patch = NonNullable<typeof comment.$inferSelect.patch>;
type Current = Pick<
  typeof task.$inferSelect,
  "title" | "body" | "side" | "projectId"
>;

/** Older suggestions may have no saved text baseline. */
export function taskSuggestionState(task: Current, patch: Patch | null) {
  const { base, title, body, side } = patch ?? {};
  const pending = {
    ...(title !== undefined && title !== task.title && { title }),
    ...(body !== undefined && body !== task.body && { body }),
    ...(side !== undefined && side !== task.side && { side }),
  };
  const conflict =
    (pending.title !== undefined &&
      base?.title !== undefined &&
      task.title !== base.title) ||
    (pending.body !== undefined &&
      base?.body !== undefined &&
      task.body !== base.body) ||
    (pending.side !== undefined &&
      (task.side !== base?.side || task.projectId !== base?.projectId));
  return { pending, conflict, matches: !Object.keys(pending).length };
}
