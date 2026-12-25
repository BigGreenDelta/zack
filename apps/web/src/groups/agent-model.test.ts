import { expect, it } from "vitest";
import { choiceRows, withProject } from "./agent-model";

const project = (
  slug: string,
  parent: string | null = null,
  more: { archived?: boolean; most?: "view" | "edit" } = {},
) => ({
  slug,
  name: slug,
  parent,
  archived: false,
  most: "edit" as const,
  ...more,
});
const projects = [
  project("board"),
  project("garden"),
  project("minutes", "board"),
  project("budget", "board", { most: "view" }),
  project("old", null, { archived: true }),
  // Its parent is not among them: shown on its own.
  project("orphan", "hidden"),
];

it("gives subprojects the level of the chosen project above them", () => {
  const rows = choiceRows(projects, [
    { project: "board", level: "edit" },
    { project: "minutes", level: "view" },
  ]);
  expect(rows.map((row) => [row.slug, row.depth, row.level, row.from])).toEqual(
    [
      ["board", 0, "edit", null],
      ["minutes", 1, "view", null],
      ["budget", 1, "view", "board"],
      ["garden", 0, null, null],
      ["orphan", 0, null, null],
    ],
  );
});

it("sets, changes and takes out one project", () => {
  const one = withProject([], "board", "edit");
  expect(one).toEqual([{ project: "board", level: "edit" }]);
  const two = withProject(one, "garden", "view");
  expect(withProject(two, "board", "view")).toEqual([
    { project: "board", level: "view" },
    { project: "garden", level: "view" },
  ]);
  expect(withProject(two, "garden", null)).toEqual(one);
});
