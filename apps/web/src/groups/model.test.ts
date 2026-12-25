import { expect, it } from "vitest";
import {
  candidates,
  countLevels,
  groupsPlace,
  hiddenFrom,
  levelOf,
  matches,
  type Overview,
  projectRows,
} from "./model";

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
      projects: [
        { slug: "board", level: "edit" },
        { slug: "old-closed", level: "edit" },
      ],
    },
    {
      id: "2",
      name: "Team",
      members: [],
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

it("names the people a project is hidden from", () => {
  const person = (handle: string, owner = false, disabled = false) => ({
    handle,
    name: handle,
    owner,
    disabled,
  });
  const full: Overview = {
    ...overview,
    people: [
      person("boss", true),
      person("ann"),
      person("ben"),
      person("gone", false, true),
    ],
    groups: [{ ...overview.groups[0], members: ["ann"] }, overview.groups[1]],
  };
  const names = Object.fromEntries(
    projectRows(full).map((row) => [
      row.slug,
      hiddenFrom(row, full).map(({ handle }) => handle),
    ]),
  );
  expect(names).toEqual({
    website: [],
    board: ["ben"],
    hiring: ["ann", "ben"],
    budget: ["ben"],
    "old-closed": ["ben"],
  });
});

it("counts what a group can do, subprojects included", () => {
  const rows = projectRows(overview);
  expect(countLevels(overview.groups[0], rows)).toEqual({ edit: 3, view: 0 });
  expect(countLevels(overview.groups[1], rows)).toEqual({ edit: 0, view: 1 });
});

it("finds every typed word, without accents and capitals", () => {
  expect(matches("cafe ann", "Ann Weber", "Caf\u00e9")).toBe(true);
  expect(matches("ann ben", "Ann Weber")).toBe(false);
});

it("reads its place from an address and drops the rest", () => {
  expect(groupsPlace({ tab: "who", who: "ann", group: 3 })).toEqual({
    tab: "who",
    who: "ann",
  });
  expect(groupsPlace({ tab: "nope", project: "" })).toEqual({});
});
