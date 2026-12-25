/**
 * The workspace's own rules for agents as an agent reads them: the operation is
 * in `ops/agent-rules.ts`. `prime` returns this text beside the manual, not in
 * it: an installed hook from before it prints only a manual of up to 6 KB.
 * No database in here, the CLI bundles it.
 */
const heading = `## Rules of this workspace, set by its owner
Follow them like the rules above. They give you no more access than you have.`;

export const renderAgentRules = (text: string) =>
  text ? `${heading}\n\n${text}` : undefined;

/** The rules in the answer of `prime`, if there are any. */
export function agentRulesOf(prime: unknown) {
  return prime &&
    typeof prime === "object" &&
    "workspaceRules" in prime &&
    typeof prime.workspaceRules === "string"
    ? prime.workspaceRules
    : undefined;
}

/**
 * What a hook prints with the rules at its end. A harness drops the whole
 * output above its limit, so the rules are cut at a line, and say so.
 */
export function withAgentRules(
  text: string,
  rules: string | undefined,
  limit = Number.POSITIVE_INFINITY,
) {
  if (!rules) return text;
  const whole = `${text}\n\n${rules}`;
  if (whole.length <= limit) return whole;
  const rest =
    "\n(Cut here. Read all rules of this workspace with `zack prime`.)";
  const room = whole.slice(0, Math.max(text.length, limit - rest.length));
  const end = Math.max(room.lastIndexOf("\n"), room.lastIndexOf(" "));
  return room.slice(0, Math.max(text.length, end)).trimEnd() + rest;
}
