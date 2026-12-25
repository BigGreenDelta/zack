import { OpError } from "../errors.ts";
import type { Actor } from "../ops/define.ts";

/**
 * A refusal that says which level is missing and who can give it. `project` is
 * a name only when the caller can read that project.
 */
export function needsLevel(
  need: "edit" | "admin" | "create",
  actor: Pick<Actor, "kind">,
  project?: string,
) {
  const where = project ? `in ${project}` : "in its project";
  const agent = actor.kind === "agent";
  if (need === "create")
    return new OpError(
      "forbidden",
      "Only a workspace owner can create a project, or an Admin of the parent project a subproject.",
      agent
        ? "Ask your human for the project, or use one you may edit."
        : "Ask a workspace owner for the project, or use one you may edit.",
    );
  if (need === "admin")
    return new OpError(
      "forbidden",
      `This needs the level Admin ${where}.`,
      agent
        ? "An agent has Edit at most. Leave this step to a person with Admin there, or to a workspace owner."
        : "An Admin of the project or a workspace owner can do this, or give your group the level.",
    );
  return new OpError(
    "forbidden",
    `This needs the level Edit ${where}.`,
    agent
      ? "Choose a project you may edit, or ask your human. With View you can read, suggest a change to a page and report one."
      : "An Admin of the project or a workspace owner can give your group the level. With View you can read, suggest a change to a page and report one.",
  );
}
