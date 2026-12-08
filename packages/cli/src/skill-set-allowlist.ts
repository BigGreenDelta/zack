/**
 * Operations planned by open branches (`requests` / `stecker-2-anfragen.md` and
 * `runner` / `stecker-6-runner.md`) that Zack's workflow skills intentionally target.
 * Remove each entry once the corresponding branch lands in `packages/core/src/ops`.
 */
export const upcomingSkillOperations = new Set([
  // From requests (stecker-2-anfragen.md)
  "request.ack",
  "request.approval",
  "request.ask",
  "request.claim",
  "request.clarify",
  "request.consume",
  "request.deliver",
  "request.handoff",
  "request.list",
  "request.takeover",
  "request.wait",
  "secret.get",
  "task.stand",
  // From runner (stecker-6-runner.md)
  "worker.assign",
  "worker.list",
]);
