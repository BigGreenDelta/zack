import { expect, it } from "vitest";
import { allNav, navId } from "../shell/nav";
import { inRail, navGroups, railPlace } from "./nav";

const rail = navGroups.flatMap((group) => group.items);

it("reaches every place of the new design from Classic, with the same keys", () => {
  // Classic's "Aufgaben" is the page with every view; the bar's tab is `/`.
  const name = (id: string) => (id === "/alle" ? "/" : id);
  const places = (items: typeof allNav) =>
    Object.fromEntries(
      items.map((item) => [
        name(navId(item)),
        [item.label, item.shortcut, item.hint],
      ]),
    );
  expect(places(rail)).toEqual(places(allNav));
});

it("lights one entry of the rail for every page", () => {
  const shown = new Set(rail.filter(inRail).map((item) => item.to));
  expect(railPlace("/backlog")).toBe("/");
  expect(railPlace("/agents")).toBe("/team");
  expect(railPlace("/verlauf")).toBe("/team");
  expect(railPlace("/projekte/tonregal")).toBe("/projekte");
  for (const item of rail.filter((entry) => !entry.secondary))
    expect(shown).toContain(railPlace(item.to));
});
