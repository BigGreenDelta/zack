import { agentRulesOf, withAgentRules } from "@zack/core/agent-rules";
import { standingBlock as instructions } from "@zack/core/rules";

export type StandingIdentity = { url: string; handle: string; person?: string };

export const standingVersion = 5;
const begin = "<!-- zack:begin";
const end = "<!-- zack:end -->";
export const cursorHeader =
  "---\ndescription: Zack workspace instructions\nalwaysApply: true\n---\n\n";

function inline(value: string, budget: number) {
  let text = "";
  for (const char of value.replace(/[\p{C}<>`@]/gu, "").replace(/\s+/gu, " ")) {
    if (Buffer.byteLength(text + char) > budget) break;
    text += char;
  }
  return text;
}

export function standingBlock({ url, handle, person }: StandingIdentity) {
  const identity = person ? `, an agent of ${inline(person, 100)}` : "";
  return `${begin} v${standingVersion} -->
${instructions(inline(url, 240), `@${inline(handle, 64)}${identity}`)}
${end}
`;
}

export function findStandingBlock(text: string) {
  const pattern =
    /^<!-- zack:begin v(\d+)(?: · [^\r\n]*)? -->\r?\n[\s\S]*?^<!-- zack:end -->\r?\n?/m;
  const bom = Number(text.startsWith("\uFEFF"));
  const match = pattern.exec(text.slice(bom));
  const markerCount = [...text.matchAll(/<!--\s*zack:(?:begin|end)\b/g)].length;
  if (!markerCount) return { state: "missing" } as const;
  if (!match || markerCount !== 2) return { state: "damaged" } as const;
  return {
    state: "present",
    version: Number(match[1]),
    offset: match.index + bom,
    text: match[0],
  } as const;
}

/** An agent's manual, unless the prime was scoped and carries a brief. */
export function manualText(value: unknown): string | undefined {
  if (
    value &&
    typeof value === "object" &&
    "manual" in value &&
    typeof value.manual === "string" &&
    !("brief" in value)
  )
    return withAgentRules(value.manual, agentRulesOf(value));
}
