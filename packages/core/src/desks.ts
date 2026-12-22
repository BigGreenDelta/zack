/**
 * Who sits where: what every person and agent is doing right now, as the
 * desks under the page and the team room draw it.
 *
 * Pure and free of database imports. The web computes it from the reads it
 * already has (`actor.list`, `task.list`, `inbox.list`, `request.list`), the
 * desktop app follows the same rules in `desks.rs`; both run the cases in
 * `test/desks.cases.json`.
 */

/**
 * - `hands`: gives work to another agent, and it waits for your release.
 * - `asks`: stands still until you act (a question, a release, a task of yours).
 * - `works`: a started task that moved lately, or a running timer.
 * - `waits`: everything started is blocked, but not by you.
 * - `idle`: none of it.
 */
export type DeskState = "hands" | "asks" | "works" | "waits" | "idle";

export type DeskActor = {
  handle: string;
  kind: "human" | "agent";
  name?: string | null;
};
export type DeskTask = {
  num: number;
  status: string;
  assignee?: string | null;
  /** Why it stands still, in words. */
  blocker?: string | null;
  /** The open tasks it waits for. */
  blockedBy?: readonly number[] | null;
  updatedAt: string;
  /** Handles whose timer runs on it. */
  timing?: readonly string[] | null;
};
/** A card of my pile that somebody is stopped on, in the pile's order. */
export type DeskCard = {
  key: string;
  from?: string | null;
  task?: number | null;
  /** The agent a hand-over goes to once released. */
  to?: string | null;
};
export type Desk = {
  handle: string;
  state: DeskState;
  /** The task the state is about. */
  task?: number;
  /** The card of mine that releases it. */
  card?: string;
  /** Who gets the hand-over. */
  to?: string;
};

/** A started task that did not move for this long is not "being worked on". */
export const freshHours = { agent: 24, human: 72 } as const;

const open = new Set(["todo", "doing", "review"]);

export function desks({
  me,
  actors,
  tasks,
  cards,
  now,
}: {
  me: string;
  actors: readonly DeskActor[];
  tasks: readonly DeskTask[];
  cards: readonly DeskCard[];
  now: Date;
}): Desk[] {
  const mine = new Set(
    tasks
      .filter((task) => task.assignee === me && open.has(task.status))
      .map((task) => task.num),
  );
  return actors
    .filter((actor) => actor.handle !== me)
    .map(({ handle, kind }): Desk => {
      const giving = cards.find((card) => card.from === handle && card.to);
      if (giving?.to)
        return {
          handle,
          state: "hands",
          to: giving.to,
          card: giving.key,
          ...(giving.task ? { task: giving.task } : {}),
        };
      // The one a hand-over goes to waits as much as the one who asks.
      const card = cards.find(
        (entry) => entry.to === handle || entry.from === handle,
      );
      if (card)
        return {
          handle,
          state: "asks",
          card: card.key,
          ...(card.task ? { task: card.task } : {}),
        };
      const own = tasks
        .filter((task) => task.assignee === handle && open.has(task.status))
        .toSorted((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt));
      const onMe = own.find((task) =>
        task.blockedBy?.some((num) => mine.has(num)),
      );
      if (onMe) return { handle, state: "asks", task: onMe.num };
      const blocked = (task: DeskTask) =>
        !!task.blocker || !!task.blockedBy?.length;
      const timed = tasks.find((task) => task.timing?.includes(handle));
      if (timed) return { handle, state: "works", task: timed.num };
      const since = +now - freshHours[kind] * 3_600_000;
      const busy = own.find(
        (task) =>
          task.status === "doing" &&
          !blocked(task) &&
          Date.parse(task.updatedAt) >= since,
      );
      if (busy) return { handle, state: "works", task: busy.num };
      const stuck = own.find(blocked);
      if (stuck) return { handle, state: "waits", task: stuck.num };
      return { handle, state: "idle" };
    });
}

const rank: Record<DeskState, number> = {
  hands: 0,
  asks: 0,
  works: 1,
  waits: 2,
  idle: 3,
};

/**
 * The order of the desks. People keep their place (by name), so you find
 * them without looking. Agents come in the order of what they do, and whoever
 * gets a hand-over sits right beside the one who gives it.
 */
export function deskOrder(
  list: readonly Desk[],
  actors: readonly DeskActor[],
): Desk[] {
  const byHandle = new Map(actors.map((actor) => [actor.handle, actor]));
  const name = (desk: Desk) =>
    (byHandle.get(desk.handle)?.name || desk.handle).toLowerCase();
  const byName = (a: Desk, b: Desk) =>
    name(a) < name(b) ? -1 : name(a) > name(b) ? 1 : 0;
  const people = list.filter(
    (desk) => byHandle.get(desk.handle)?.kind !== "agent",
  );
  const agents = list
    .filter((desk) => byHandle.get(desk.handle)?.kind === "agent")
    .toSorted((a, b) => rank[a.state] - rank[b.state] || byName(a, b));
  for (const desk of [...agents]) {
    if (desk.state !== "hands" || !desk.to) continue;
    const from = agents.findIndex((entry) => entry.handle === desk.to);
    if (from < 0) continue;
    const [taker] = agents.splice(from, 1);
    agents.splice(agents.indexOf(desk) + 1, 0, taker);
  }
  return [...people.toSorted(byName), ...agents];
}
