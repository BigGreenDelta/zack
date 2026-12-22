import { useQuery } from "@tanstack/react-query";
import {
  type Desk,
  type DeskCard,
  deskOrder,
  desks as deskStates,
} from "@zack/core/desks";
import {
  cardOrder,
  compareCards,
  waitingCards,
  waitingCount,
} from "@zack/core/inbox-cards";
import { useMemo } from "react";
import type { InboxItem } from "../inbox/model";
import { opQuery } from "../lib/api";
import { shellQueries, useActors, useMe } from "../shell/data";
import type { Actor, TaskCard, TaskFilter } from "../tasks/model";

/** Everybody's open work: what the desks and the start page read. */
export const openWork: TaskFilter = {
  statuses: ["draft", "backlog", "todo", "doing", "review"],
  limit: 500,
};
export const openWorkQuery = opQuery("task.list", openWork);
/** The agents' open requests; the pile draws its cards from the same read. */
export const openRequestsQuery = opQuery("request.list", {
  open: true,
  limit: 50,
});

/** A card of mine that stops somebody, with what the room says about it. */
export type WaitingCard = DeskCard & { request?: string; title: string };

export type Seat = Desk & {
  actor: Actor;
  about?: TaskCard;
  /** The card of mine this desk waits for. */
  asks?: WaitingCard;
};

/** The cards of my pile somebody is stopped on, in the pile's order. */
export function useWaitingCards() {
  const { data: inbox } = useQuery(shellQueries.inbox);
  const { data: requests } = useQuery({
    ...openRequestsQuery,
    enabled: !!inbox?.some((row) => row.requestId),
  });
  return useMemo(() => {
    const byId = new Map(requests?.requests.map((row) => [row.id, row]) ?? []);
    return waitingCards<InboxItem>(inbox ?? [])
      .map((card) => ({ card, order: cardOrder(card) }))
      .filter(({ order }) => order.waiting)
      .toSorted((a, b) => compareCards(a.order, b.order))
      .map(({ card }): WaitingCard => {
        const [lead] = card.rows;
        const request = lead.requestId ? byId.get(lead.requestId) : undefined;
        const released =
          request?.handoff && request.to && !request.decision
            ? request.to
            : null;
        return {
          key: card.key,
          from: request?.from ?? lead.from,
          task: request?.task ?? lead.task,
          to: released,
          title: request?.question.question ?? lead.title ?? "",
          ...(lead.requestId ? { request: lead.requestId } : {}),
        };
      });
  }, [inbox, requests]);
}

/** Every desk but mine, in order, with the task its state is about. */
export function useDesks() {
  const me = useMe();
  const { list } = useActors();
  const { data: tasks, dataUpdatedAt } = useQuery(openWorkQuery);
  const { data: inbox } = useQuery(shellQueries.inbox);
  const cards = useWaitingCards();
  const seats = useMemo(() => {
    const byHandle = new Map(list.map((actor) => [actor.handle, actor]));
    const byNum = new Map(tasks?.map((task) => [task.num, task]) ?? []);
    const byKey = new Map(cards.map((card) => [card.key, card]));
    const states = deskStates({
      me: me.handle,
      actors: list,
      tasks: tasks ?? [],
      cards,
      // The hour of the read, so the server's page and the first paint agree.
      now: new Date(dataUpdatedAt || Date.now()),
    });
    return deskOrder(states, list).flatMap((desk): Seat[] => {
      const actor = byHandle.get(desk.handle);
      return actor
        ? [
            {
              ...desk,
              actor,
              about: desk.task ? byNum.get(desk.task) : undefined,
              asks: desk.card ? byKey.get(desk.card) : undefined,
            },
          ]
        : [];
    });
  }, [list, tasks, cards, me.handle, dataUpdatedAt]);
  return { me, seats, cards, waiting: waitingCount(inbox ?? []) };
}

/** What a person is called at their desk. */
export const seatName = (actor: Pick<Actor, "kind" | "name" | "handle">) =>
  actor.kind === "agent" ? actor.handle : actor.name.split(" ")[0];
