import { expect, it } from "vitest";
import {
  asksFirst,
  type Choice,
  candidates,
  countLevels,
  groupsPlace,
  hiddenFrom,
  levelOf,
  levelsFor,
  matches,
  type Overview,
  type ProjectRow,
  projectRows,
  sideEffects,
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
    website: ["ann", "ben"],
    board: ["ben"],
    hiring: ["ann", "ben"],
    budget: ["ben"],
    "old-closed": ["ben"],
  });
});

it("counts what a group can do, subprojects included", () => {
  const rows = projectRows(overview);
  expect(countLevels(overview.groups[0], rows)).toEqual({
    admin: 0,
    edit: 3,
    view: 0,
  });
  expect(countLevels(overview.groups[1], rows)).toEqual({
    admin: 0,
    edit: 0,
    view: 1,
  });
});

it("tells what a change does to the other groups", () => {
  const everyone = {
    id: "0",
    name: "Everyone",
    members: ["ann", "ben"],
    builtIn: true,
    projects: [
      { slug: "website", level: "view" as const },
      { slug: "budget", level: "none" as const },
    ],
  };
  const person = (handle: string) => ({
    handle,
    name: handle,
    owner: false,
    disabled: false,
  });
  const [founders, team] = overview.groups;
  const nested: Overview = {
    ...overview,
    people: [person("ann"), person("ben")],
    groups: [everyone, { ...founders, members: ["ann"] }, team],
    projects: [...overview.projects, project("pages", "website")],
  };
  const [all, first, second] = nested.groups;
  const effects = (slugs: string[], level: Choice, group = second) => {
    const found = sideEffects(
      nested,
      group,
      projectRows(nested).filter(({ slug }) => slugs.includes(slug)),
      level,
    );
    const named = (changes: typeof found.lost) =>
      changes.map(({ row, groups }) =>
        [row.slug, ...groups.map(({ name }) => name)].join(" "),
      );
    return {
      lost: named(found.lost),
      gained: named(found.gained),
      people: found.people,
      split: found.split.map(({ slug }) => slug),
      asks: asksFirst(found, group, level),
    };
  };
  const nothing = { lost: [], gained: [], people: [], split: [] };
  // Another group's level takes nothing from Everyone.
  expect(effects(["website"], "edit")).toEqual({ ...nothing, asks: false });
  // A subproject alone stops following, and the others keep what they have.
  expect(effects(["pages"], "edit")).toEqual({
    ...nothing,
    split: ["pages"],
    asks: true,
  });
  expect(effects(["pages"], "none")).toMatchObject({ split: ["pages"] });
  // With its parent it goes on following.
  expect(effects(["website", "pages"], "admin")).toEqual({
    ...nothing,
    asks: false,
  });
  // Without Everyone, only the groups are left, subprojects included.
  expect(effects(["website"], "none", all)).toEqual({
    ...nothing,
    people: ["ann", "ben"],
    asks: true,
  });
  // Following the parent again takes the own levels of all groups away.
  expect(effects(["hiring"], "parent")).toEqual({
    lost: ["hiring Team"],
    gained: ["hiring Founders"],
    people: [],
    split: [],
    asks: true,
  });
  // A setting of its own that is None holds, and "parent" ends it.
  expect(
    levelOf(
      first,
      projectRows(nested).find(({ slug }) => slug === "budget") as ProjectRow,
    ),
  ).toBe("none");
  expect(effects(["budget"], "parent", first).gained).toEqual([
    "budget Founders",
  ]);
});

it("offers Everyone no Admin", () => {
  expect(levelsFor({ builtIn: true })).toEqual(["edit", "view", "none"]);
  expect(levelsFor({ builtIn: false })[0]).toBe("admin");
  // An Admin may lower it, and never raise it from None.
  expect(levelsFor({ builtIn: true }, "none", false)).toEqual(["none"]);
  expect(levelsFor({ builtIn: true }, "view", false)).toHaveLength(3);
  expect(levelsFor({ builtIn: false }, "none", false)).toHaveLength(4);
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
