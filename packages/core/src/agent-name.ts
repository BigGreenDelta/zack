import { fieldLimits } from "./text-limits.ts";

export function handleBase(value: string) {
  return value
    .toLowerCase()
    .normalize("NFC")
    .replaceAll("ä", "ae")
    .replaceAll("ö", "oe")
    .replaceAll("ü", "ue")
    .replaceAll("ß", "ss")
    .normalize("NFD")
    .replace(/\p{Mark}/gu, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 68);
}

export function agentFront(handle: string, person: string) {
  return handle.endsWith(`-${person}`)
    ? handle.slice(0, -person.length - 1)
    : handle;
}

/** Number the front, leaving room for the whole owner handle. */
export function agentCandidate(front: string, person: string, number = 1) {
  const ending = `${number > 1 ? `-${number}` : ""}-${person}`;
  const room = fieldLimits.slug - ending.length;
  if (room < 1) return "";
  const base =
    front.length > room ? front.slice(0, room).replace(/-+$/, "") : front;
  return base + ending;
}

export function suggestedAgent(
  name: string,
  person: string,
  taken: Set<string>,
) {
  const front = handleBase(name) || "user";
  let number = 1;
  let handle = agentCandidate(front, person);
  while (handle && taken.has(handle))
    handle = agentCandidate(front, person, ++number);
  return handle;
}

/** An untouched custom front survives name edits. Clearing it resumes suggestions. */
export function agentFormHandle(
  agent: { handle: string; name: string } | undefined,
  name: string,
  typed: string | undefined,
  person: string,
  taken: Set<string>,
) {
  if (typed) return agentCandidate(typed, person);
  if (typed === undefined && agent) {
    const original = agentCandidate(agentFront(agent.handle, person), person);
    if (original !== suggestedAgent(agent.name, person, taken)) return original;
  }
  return suggestedAgent(name.trim() || "Claude", person, taken);
}

/** Handles can be taken. A person's agent can even have the same display name. */
export function isAiAuthor(actor: {
  kind: string;
  ownerId: string | null;
  name: string;
}) {
  return (
    actor.kind === "agent" &&
    actor.ownerId === null &&
    (actor.name === "Zack AI" || actor.name === "Zack KI")
  );
}
