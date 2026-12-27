import { useLocation } from "@tanstack/react-router";
import { useEffect } from "react";
import { keepInSight } from "../agent-rules/keep-in-sight";

export const signInHash = (id: string) => `connection-${id}`;
export const agentHash = (handle: string) => `agent-card-${handle}`;

/** Older inbox items and ended pairings only identify the agent. */
export function agentLink(meta?: Record<string, unknown> | null) {
  const id = meta?.connectionId ?? meta?.connection;
  const agent = meta?.agentHandle;
  const hash =
    typeof id === "string"
      ? signInHash(id)
      : typeof agent === "string"
        ? agentHash(agent)
        : undefined;
  return { to: "/agents" as const, hash };
}

type Handles = ReadonlyMap<string, { handle: string }>;
export function currentAgentHash(hash: string, byHandle: Handles) {
  if (!hash.startsWith("agent-card-")) return hash;
  const actor = byHandle.get(hash.slice("agent-card-".length));
  return actor ? agentHash(actor.handle) : hash;
}

/** The list can arrive after the route. Do not reopen a fold on a refresh. */
export function useSignInJump(
  connections: { id: string }[] | undefined,
  byHandle: Handles,
) {
  const requested = useLocation({ select: (location) => location.hash });
  const hash = currentAgentHash(requested, byHandle);
  const step = useLocation({ select: (location) => location.state.key });
  const ready =
    hash.startsWith("agent-card-") ||
    connections?.some(({ id }) => signInHash(id) === hash);
  // biome-ignore lint/correctness/useExhaustiveDependencies: selecting the same sign-in again reopens it.
  useEffect(() => {
    if (!ready) return;
    const target = document.getElementById(hash);
    if (target instanceof HTMLDetailsElement) {
      target.open = true;
      target.querySelector("summary")?.focus({ preventScroll: true });
    }
    return keepInSight(hash);
  }, [hash, ready, step]);
}
