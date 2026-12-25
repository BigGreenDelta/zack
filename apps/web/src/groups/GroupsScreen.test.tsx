import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { opKey } from "../lib/api";
import { GroupsScreen } from "./GroupsScreen";
import type { GroupsPlace, Overview } from "./model";

const me = vi.hoisted(() => ({ role: "owner", kind: "human" }));
const actors = vi.hoisted(() => ({
  humans: [
    { handle: "toni", name: "Toni", kind: "human" },
    { handle: "lea", name: "Lea", kind: "human" },
  ],
  agents: [{ handle: "helper", name: "Helper", kind: "agent" }],
}));
vi.mock("../shell/data", () => ({
  useMe: () => me,
  useActors: () => actors,
}));

const project = (slug: string, name: string) => ({
  slug,
  name,
  parent: null,
  archived: false,
});
const overview: Overview = {
  enforced: true,
  people: [
    { handle: "toni", name: "Toni", owner: true, disabled: false },
    { handle: "lea", name: "Lea", owner: false, disabled: false },
  ],
  groups: [
    {
      id: "1",
      name: "Management",
      members: ["toni"],
      projects: [{ slug: "budget", level: "edit" }],
    },
    {
      id: "2",
      name: "Design",
      members: ["lea"],
      projects: [{ slug: "poster", level: "view" }],
    },
  ],
  projects: [
    project("budget", "Budget"),
    project("poster", "Poster"),
    project("garden", "Garden"),
  ],
};

beforeEach(() => {
  me.role = "owner";
});

function show(start: GroupsPlace = {}, data: Overview = overview) {
  const client = new QueryClient();
  client.setQueryData(opKey("group.list", {}), data);
  client.setQueryData(opKey("access.sees", { actor: "lea" }), {
    actor: { handle: "lea", name: "Lea", kind: "human" },
    person: null,
    own: false,
    projects: [
      {
        ...project("budget", "Budget"),
        level: "none",
        why: "groups",
        groups: [],
      },
      {
        ...project("poster", "Poster"),
        level: "view",
        why: "groups",
        groups: ["Design"],
      },
      {
        ...project("garden", "Garden"),
        level: "edit",
        why: "open",
        groups: [],
      },
    ],
  });
  return renderToStaticMarkup(
    <LanguageProvider language="en">
      <QueryClientProvider client={client}>
        <GroupsScreen start={start} />
      </QueryClientProvider>
    </LanguageProvider>,
  );
}

it("lists the groups with their numbers and says what a group is", () => {
  const html = show();
  expect(html).toContain("A group is a set of people");
  expect(html).toContain("Management");
  expect(html).toContain("1 person, 1 project");
  expect(html).toContain("Edit in 1 project");
  expect(show({ group: "2" })).toContain("View in 1 project");
});

it("shows every project with every group and from whom it is hidden", () => {
  const html = show({ tab: "projects" });
  expect(html).toContain("Hidden from Lea");
  expect(html).toContain("Only hidden (2)");
  expect(html.match(/scope="col"/g)).toHaveLength(3);
  expect(html.match(/scope="row"/g)).toHaveLength(3);
});

it("shows what one person sees, with the level and the reason", () => {
  const html = show({ tab: "who", who: "lea" });
  expect(html).toContain("What Lea sees");
  expect(html).toContain("2 of 3 projects");
  expect(html).toContain("Through Design");
  expect(html).toContain("Helper");
});

it("helps with the first group", () => {
  const html = show({}, { ...overview, groups: [] });
  expect(html).toContain("Create the first group");
});

it("shows a member nothing of the groups", () => {
  me.role = "member";
  const html = show({ tab: "projects" });
  expect(html).not.toContain("Management");
  expect(html).not.toContain("Budget");
});
