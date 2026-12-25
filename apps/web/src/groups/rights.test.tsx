import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import { ProjectCrm } from "../crm/ProjectCrm";
import { LanguageProvider } from "../i18n";
import { opKey } from "../lib/api";
import { ProjectArchive } from "../projects/Archive";
import { archivedProjectsQuery } from "../projects/data";
import { Timeline } from "../timeline/Timeline";
import { SuggestChange } from "../wiki/SuggestChange";
import { MadeProject } from "./MadeProject";
import { ProjectAccess } from "./ProjectAccess";
import { useMayEditIn, useRights } from "./rights";
import { VisibleTo } from "./VisibleTo";

const me = vi.hoisted(() => ({ role: "member", kind: "human", handle: "lea" }));
const list = vi.hoisted(() =>
  (["view", "edit", "admin", "none"] as const).map((level) => ({
    id: `id-${level}`,
    slug: level,
    name: `Project ${level}`,
    level,
    parentId: null,
    tier: "firma",
  })),
);
vi.mock("../shell/data", async (original) => ({
  ...(await original<object>()),
  useProjects: () => ({
    list,
    byId: new Map(list.map((p) => [p.id, p])),
    bySlug: new Map(list.map((p) => [p.slug, p])),
    hue: () => undefined,
  }),
  useMe: () => me,
  useActors: () => ({ humans: [], agents: [], byHandle: new Map() }),
}));

const client = new QueryClient();
const show = (node: ReactNode) =>
  renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <LanguageProvider language="en">{node}</LanguageProvider>
    </QueryClientProvider>,
  );
const probe: { rights?: ReturnType<typeof useRights>; page?: boolean } = {};
function Probe() {
  probe.rights = useRights();
  return null;
}
function PageProbe({ project }: { project: string | null }) {
  probe.page = useMayEditIn(project);
  return null;
}
function rights() {
  show(<Probe />);
  if (!probe.rights) throw new Error("not rendered");
  return probe.rights;
}

beforeEach(() => {
  me.role = "member";
  me.kind = "human";
});

it("lets a level do what it may and no more", () => {
  const { owner, mayEdit, mayAdmin, mayShare } = rights();
  expect(owner).toBe(false);
  expect(list.map((p) => mayEdit(p.slug))).toEqual([false, true, true, false]);
  expect(list.map((p) => mayEdit(p.id))).toEqual([false, true, true, false]);
  expect(list.map(mayAdmin)).toEqual([false, false, true, false]);
  expect(list.map(mayShare)).toEqual([false, false, true, false]);
});

it("leaves what belongs to no project to everyone, and what it does not know to the server", () => {
  const { mayEdit } = rights();
  expect(mayEdit(null)).toBe(true);
  expect(mayEdit("archived-one")).toBe(true);
});

it("never offers to share while a project is only being made, or to an agent", () => {
  expect(rights().mayShare({ id: "temp-1", level: "admin" })).toBe(false);
  me.kind = "agent";
  expect(rights().mayShare(list[2])).toBe(false);
});

type Explained = OpOutput<"access.explain">;
const human = (name: string, level: Explained["everyone"], role = "groups") =>
  ({
    handle: name.toLowerCase(),
    name,
    kind: "human",
    level,
    why: role,
    groups: [],
  }) as Explained["people"][number];
const explained = (slug: string, answer: Partial<Explained>) =>
  client.setQueryData(opKey("access.explain", { project: slug }), {
    project: slug,
    open: false,
    everyone: "none",
    closedBy: null,
    groups: [],
    otherGroups: [],
    people: [human("Toni", "admin", "owner"), human("Lea", "none")],
    ...answer,
  });
const has = (...names: string[]) =>
  names.map((name) => ({ name, level: "view" as const }));

it("says who sees a new project, also after it was shared, and offers to share it", () => {
  const admin = list[2] as never;
  const note = () => show(<MadeProject project={admin} onClose={() => {}} />);
  explained("admin", {});
  expect(note()).toContain("Only workspace owners see Project admin.");
  expect(note()).toContain('aria-label="Share Project admin"');
  explained("admin", { open: true, everyone: "view" });
  expect(note()).toContain("Project admin is visible to: Everyone");
  expect(note()).not.toContain("Only workspace owners");
  explained("admin", { groups: has("Design", "Support") });
  expect(note()).toContain("Project admin is visible to: Design, Support");
  explained("admin", { people: [human("Toni", "admin", "owner")] });
  expect(note()).toContain("You are the only person here.");
  expect(show(<MadeProject onClose={() => {}} />)).toBe(
    '<div role="status"></div>',
  );
});

it("says that a subproject follows its parent only while it does", () => {
  const sub = { ...list[2], parentId: "id-edit" } as never;
  const parent = { slug: "edit", name: "Project edit" };
  const note = () =>
    show(
      <MadeProject
        project={sub}
        parent={list[1] as never}
        onClose={() => {}}
      />,
    );
  const follows = "Whoever sees Project edit sees Project admin too.";
  explained("admin", {});
  expect(note()).toContain(follows);
  explained("admin", { closedBy: parent, groups: has("Design") });
  expect(note()).toContain(follows);
  const own = { slug: "admin", name: "Project admin" };
  explained("admin", { closedBy: own, groups: has("Support") });
  expect(note()).toContain("Project admin is visible to: Support");
  explained("admin", { closedBy: own });
  expect(note()).toContain("Only workspace owners see Project admin.");
});

it("names three groups that see a project and counts the others", () => {
  const line = () => show(<VisibleTo project={list[2] as never} />);
  explained("admin", { groups: has("Design", "Support", "Workshop") });
  expect(line()).toContain("Visible to: Design, Support, Workshop<");
  explained("admin", {
    open: true,
    groups: has("Design", "Support", "Workshop", "Shop"),
  });
  expect(line()).toContain("Visible to: Everyone, Design, Support and 2 more");
  explained("admin", {});
  expect(line()).toContain("Only workspace owners see it. Share");
  explained("admin", { people: [human("Toni", "admin", "owner")] });
  expect(line()).toContain("Share this project");
  expect(line()).not.toContain("Only workspace owners");
});

it("knows the level in an archived project, and waits for it", () => {
  const edits = (project: string | null) => {
    show(<PageProbe project={project} />);
    return probe.page;
  };
  client.removeQueries();
  expect(edits(null)).toBe(true);
  expect(edits("view")).toBe(false);
  expect(edits("old-view")).toBe(false);
  client.setQueryData(
    archivedProjectsQuery.queryKey,
    ["view", "edit"].map((level) => ({ slug: `old-${level}`, level })) as never,
  );
  expect(edits("old-view")).toBe(false);
  expect(edits("old-edit")).toBe(true);
  client.setDefaultOptions({ queries: { staleTime: 60_000 } });
  expect(edits("gone")).toBe(true);
  // Just archived: the list from before does not have it, a new one is coming.
  void client.invalidateQueries({ queryKey: archivedProjectsQuery.queryKey });
  expect(edits("gone")).toBe(false);
  client.setDefaultOptions({});
});

it("shows an Admin the group of a parent that is archived", () => {
  client.clear();
  explained("admin", {
    closedBy: { slug: "old-parent", name: "Old parent" },
    groups: [{ name: "Design", level: "admin" }],
    otherGroups: ["Support"],
    people: [
      { ...human("Lea", "admin"), groups: ["Design"] },
      human("Mara", "none"),
    ],
  });
  const html = show(
    <ProjectAccess
      project={{ ...list[2], parentId: "id-archived" as never }}
    />,
  );
  expect(html).not.toContain("Only workspace owners");
  expect(html).toContain("Hidden from Mara");
  expect(html).toContain("Same as Old parent");
  expect(html).toContain(
    'aria-label="Design in Project admin: Admin, Same as Old parent"',
  );
});

it("lets an Admin lower Everyone, but not raise it from None", () => {
  client.clear();
  const own = { slug: "admin", name: "Project admin" };
  const design = [{ name: "Design", level: "admin" as const }];
  const html = () => show(<ProjectAccess project={list[2]} />);
  const everyone = /aria-label="Everyone in Project admin/;
  explained("admin", { closedBy: own, groups: design });
  expect(html()).not.toMatch(everyone);
  expect(html()).toMatch(/>Everyone<\/span><span[^>]*>None</);
  explained("admin", {
    closedBy: own,
    groups: design,
    open: true,
    everyone: "view",
  });
  expect(html()).toMatch(everyone);
});

it("offers to restore an archived project to its Admin only", () => {
  client.setQueryData(
    opKey("project.list", { archivedOnly: true, limit: 500 }),
    list.map((p) => ({ ...p, archivedAt: "2026-01-02T00:00:00Z" })),
  );
  const html = show(<ProjectArchive open onOpenChange={() => {}} />);
  expect(html).toContain("Project view");
  expect(html.match(/>Restore</g)).toHaveLength(1);
});

it("says on a page to be viewed that a change becomes a suggestion", () => {
  const bar = (changed: boolean) =>
    show(
      <SuggestChange
        changed={changed}
        onSend={async () => {}}
        onDiscard={() => {}}
      />,
    );
  expect(bar(false)).toContain("sent as a suggestion");
  expect(bar(false)).not.toContain("<button");
  expect(bar(true)).toContain("Send suggestion");
  expect(bar(true)).toContain("Discard");
});

it("shows an Admin who has the project, with levels to set and no groups to manage", () => {
  const answer = {
    enforced: true,
    open: false,
    everyone: "none",
    closedBy: { slug: "admin", name: "Project admin" },
    people: [
      {
        handle: "lea",
        name: "Lea",
        kind: "human",
        level: "admin",
        why: "groups",
        groups: ["Design"],
      },
    ],
    groups: [{ name: "Design", level: "admin" }],
    otherGroups: ["Support"],
  };
  client.setQueryData(opKey("access.explain", { project: "admin" }), answer);
  const html = show(<ProjectAccess project={list[2]} />);
  expect(html).toContain("Design");
  expect(html).toContain("Support");
  expect(html).toContain("Everyone");
  expect(html).not.toContain("Delete");
  expect(html).not.toContain("Rename");
});

it("offers no new contact and no new entry where a project may only be read", () => {
  const areas = (project: never) =>
    show(
      <>
        <ProjectCrm project={project} selected={null} onSelect={() => {}} />
        <Timeline project={project} subprojects={[]} />
      </>,
    );
  const [view, edit] = list.map((project) => areas(project as never));
  for (const words of ["New contact", "Entry"]) {
    expect(edit).toContain(words);
    expect(view).not.toContain(words);
  }
});
