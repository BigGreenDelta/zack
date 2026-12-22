import { describe, expect, it } from "vitest";
import figures from "../src/desk-figures.json";
import {
  type DeskActor,
  type DeskCard,
  type DeskTask,
  deskOrder,
  desks,
} from "../src/desks.ts";
import shared from "./desks.cases.json";

describe("desks", () => {
  const actors = shared.actors as DeskActor[];
  it.each(shared.cases)("$name", ({ tasks, cards, desks: expected }) => {
    const list = desks({
      me: shared.me,
      actors,
      tasks: tasks as DeskTask[],
      cards: cards as DeskCard[],
      now: new Date(shared.now),
    });
    expect(deskOrder(list, actors)).toEqual(expected);
  });

  it("draws every figure on one grid of known blocks", () => {
    const seated = (kind: "human" | "agent", hands: string[]) => [
      ...figures.head[kind],
      ...figures.back,
      ...hands,
      ...figures.legs,
    ];
    const standing = (legs: string[]) => [
      ...figures.head.human,
      ...figures.trunk,
      ...legs,
    ];
    for (const rows of [
      seated("human", figures.rest),
      ...figures.type.map((hands) => seated("agent", hands)),
      standing(figures.stand),
      ...figures.step.map(standing),
      figures.free,
    ]) {
      expect(rows).toHaveLength(figures.rows);
      for (const row of rows) {
        expect(row).toHaveLength(figures.columns);
        expect(row).toMatch(/^[.hfbdcsr]+$/);
      }
    }
  });
});
