import { expect, it } from "vitest";
import { candidates, levelOf, type Overview, projectRows } from "./model";

const project = (
  slug: string,
  parent: string | null = null,
  archived = false,
) => ({
  slug,
  name: slug,
  parent,
  archived,
});
const overview: Overview = {
  enforced: true,
  people: [],
  groups: [
    {
      id: "1",
      name: "Founders",
      members: [],
      builtIn: false,
      projects: [
        { slug: "board", level: "edit" },
        { slug: "old-closed", level: "edit" },
      ],
    },
    {
      id: "2",
      name: "Team",
      members: [],
      builtIn: false,
      projects: [{ slug: "hiring", level: "view" }],
    },
  ],
  projects: [
    project("website"),
    project("hiring", "board"),
    project("board"),
    project("budget", "board"),
    project("old", null, true),
    project("old-closed", null, true),
  ],
};

it("lists projects as a tree and names the rule that counts for each", () => {
  const rows = projectRows(overview);
  expect(rows.map(({ slug, depth, rule }) => [slug, depth, rule])).toEqual([
    ["website", 0, null],
    ["board", 0, "board"],
    ["hiring", 1, "hiring"],
    ["budget", 1, "board"],
    ["old-closed", 0, "old-closed"],
  ]);
  const [founders, team] = overview.groups;
  const levels = Object.fromEntries(
    rows.map((row) => [row.slug, [levelOf(founders, row), levelOf(team, row)]]),
  );
  expect(levels).toMatchObject({
    website: ["none", "none"],
    board: ["edit", "none"],
    hiring: ["none", "view"],
    budget: ["edit", "none"],
  });
});

it("offers a disabled person only where they still are a member", () => {
  const person = (handle: string, disabled = false) => ({
    handle,
    name: handle,
    owner: false,
    disabled,
  });
  const people = [person("mara"), person("lea", true), person("jonas", true)];
  const [group] = overview.groups;
  expect(
    candidates({ ...group, members: ["lea"] }, { ...overview, people }).map(
      ({ handle }) => handle,
    ),
  ).toEqual(["mara", "lea"]);
});
