import type { OpOutput } from "@zack/core";

type Request = OpOutput<"request.list">["requests"][number];

/**
 * What the card says for a moment after an answer: the agent has it. The
 * server will say when the agent woke up (`request.woke_at`, from the
 * `uebergaben` branch); until it does, the honest word is "zugestellt".
 * This is the one place to switch.
 */
export function deliveryLine(agent: string, row?: Request) {
  const wokeAt = (row as { wokeAt?: string | null } | undefined)?.wokeAt;
  return wokeAt
    ? `Antwort ist bei ${agent} · arbeitet weiter`
    : `Antwort ist bei ${agent} zugestellt`;
}
