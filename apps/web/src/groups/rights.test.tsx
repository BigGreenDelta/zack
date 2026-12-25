import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import { ProjectCrm } from "../crm/ProjectCrm";
import { LanguageProvider } from "../i18n";
import { opKey } from "../lib/api";
import { ProjectArchive } from "../projects/Archive";
import { Timeline } from "../timeline/Timeline";
import { SuggestChange } from "../wiki/SuggestChange";
import { MadeProject } from "./MadeProject";
import { ProjectAccess } from "./ProjectAccess";
import { useRights } from "./rights";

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
const probe: { rights?: ReturnType<typeof useRights> } = {};
function Probe() {
  probe.rights = useRights();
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

it("says who sees a new project and offers to share it", () => {
  const admin = list[2] as never;
  const alone = show(<MadeProject project={admin} onClose={() => {}} />);
  expect(alone).toContain("Only workspace owners see Project admin so far.");
  expect(alone).toContain('aria-label="Share Project admin"');
  const below = show(
    <MadeProject
      project={admin}
      parent={list[1] as never}
      onClose={() => {}}
    />,
  );
  expect(below).toContain("Whoever sees Project edit sees Project admin too.");
  expect(show(<MadeProject onClose={() => {}} />)).toBe(
    '<div role="status"></div>',
  );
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
