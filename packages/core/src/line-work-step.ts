import { scrubSecrets } from "./credential.ts";

/** The whole answer to talk that was not meant for the agent. Never shown. */
export const silentWord = "[[no-reply]]";

const tools = new Set(["Read", "Glob", "Grep", "Edit", "Write", "WebSearch"]);

// Even a basename or a tool argument can give away a private file.
export function groupStep(step: { name: string; text: string; said?: true }) {
  if (!step.said)
    return { name: tools.has(step.name) ? step.name : "Tool", text: "" };
  const text = /[\\/]|\.telegram-inbox|\d{8}-\d{6}-/.test(step.text)
    ? ""
    : scrubSecrets(step.text)
        .slice(0, 120)
        .replace(/\p{Cs}/gu, "");
  return { name: "" as const, text, said: true as const };
}
