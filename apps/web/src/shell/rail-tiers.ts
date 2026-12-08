import { useEffect, useState } from "react";
import type { Tier } from "../tasks/model";

/**
 * Which areas of the rail's project tree are folded, per person (by actor
 * id) on this browser. `<html data-tiers-closed="firma beratung">` hides
 * them; `tiersScript` sets it before first paint, so nothing jumps.
 */
const KEY = "zack.railTiers";
const ACTOR = "zack.actor";

export const tiersScript = `try{var a=localStorage.getItem("${ACTOR}"),m=JSON.parse(localStorage.getItem("${KEY}")||"{}");if(a&&m[a]&&m[a].length)document.documentElement.dataset.tiersClosed=m[a].join(" ")}catch(e){}`;

function readAll(): Record<string, Tier[]> {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "{}");
  } catch {
    return {};
  }
}

function apply(closed: Tier[]) {
  const root = document.documentElement;
  if (closed.length) root.dataset.tiersClosed = closed.join(" ");
  else delete root.dataset.tiersClosed;
}

export function useClosedTiers(actorId: string) {
  // The server knows nothing about it; the attribute already shows the truth.
  const [closed, setClosed] = useState<Tier[]>([]);
  useEffect(() => {
    const mine = readAll()[actorId] ?? [];
    try {
      localStorage.setItem(ACTOR, actorId);
    } catch {
      // Without storage the tree simply starts open.
    }
    apply(mine);
    setClosed(mine);
  }, [actorId]);
  const toggle = (tier: Tier) => {
    const next = closed.includes(tier)
      ? closed.filter((t) => t !== tier)
      : [...closed, tier];
    setClosed(next);
    apply(next);
    try {
      localStorage.setItem(
        KEY,
        JSON.stringify({ ...readAll(), [actorId]: next }),
      );
    } catch {
      // The fold still works for this visit.
    }
  };
  return { closed, toggle };
}
