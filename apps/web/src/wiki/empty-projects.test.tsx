import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactElement, ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { opQuery } from "../lib/api";
import { shellQueries } from "../shell/data";
import { docsQuery } from "./actions";
import { DocTree, SearchResults } from "./DocTree";
import { buildSections, type DocItem, visibleRows } from "./model";

const create = vi.hoisted(() => vi.fn());
/** The buttons that were drawn, by their name, so a test can press them. */
const buttons = vi.hoisted(() => new Map<string, () => void>());
vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<object>()),
  useNavigate: () => vi.fn(),
  useRouter: () => ({ subscribe: () => () => {} }),
  Link: ({ children, role }: { children: ReactNode; role?: string }) => (
    <a href="/" role={role}>
      {children}
    </a>
  ),
}));
vi.mock("./actions", async (original) => ({
  ...(await original<object>()),
  useWikiActions: () => ({ create }),
}));
vi.mock("../ui/Tooltip", () => ({
  Tooltip: ({ children }: { children: ReactElement }) => {
    const props = children.props as Record<string, unknown>;
    buttons.set(String(props["aria-label"]), props.onClick as () => void);
    return children;
  },
}));

const project = (slug: string, level = "edit", parentId?: string) => ({
  id: `id-${slug}`,
  slug,
  name: `Project ${slug}`,
  level,
  parentId: parentId ?? null,
});
const page = (slug: string, project: string | null) =>
  ({
    id: slug,
    slug,
    title: `Page ${slug}`,
    project,
    parentId: null,
    pinnedAt: null,
  }) as DocItem;

function show(
  projects: ReturnType<typeof project>[],
  pages: DocItem[],
  node = <DocTree />,
) {
  const client = new QueryClient();
  client.setQueryData(shellQueries.me.queryKey, {
    kind: "human",
    role: "member",
    handle: "lea",
  } as never);
  client.setQueryData(shellQueries.projects.queryKey, projects as never);
  client.setQueryData(docsQuery.queryKey, { stamp: "", pages });
  client.setQueryData(
    opQuery("search", { query: "kiln", limit: 20 }).queryKey,
    {
      docs: [],
    } as never,
  );
  buttons.clear();
  return renderToStaticMarkup(
    <LanguageProvider language="en">
      <QueryClientProvider client={client}>{node}</QueryClientProvider>
    </LanguageProvider>,
  );
}
const labels = (projects: ReturnType<typeof project>[], pages: DocItem[]) =>
  buildSections(pages, projects, "en").map(({ label }) => label);

beforeEach(() => create.mockClear());

it("lists every project in the order of the project list, with or without pages", () => {
  const projects = [
    project("shed"),
    project("garden"),
    project("pond", "edit", "id-garden"),
    project("kiln"),
  ];
  expect(labels(projects, [page("a", "garden"), page("b", null)])).toEqual([
    "General",
    "Project shed",
    "Project garden",
    "Project pond",
    "Project kiln",
  ]);
  const html = show(projects, [page("a", "garden")]);
  for (const { name } of projects) expect(html).toContain(`>${name}</span>`);
});

it("names an archived project only while it has pages", () => {
  // Archived projects, and those closed to the person, are not in the list.
  expect(labels([project("shed")], [])).toEqual(["Project shed"]);
  expect(labels([project("shed")], [page("a", "old")])).toEqual([
    "Project shed",
    "old",
  ]);
});

it("makes the first page in the empty project whose + is pressed", () => {
  show([project("shed"), project("garden")], [page("a", "shed")]);
  buttons.get("New page in Project garden")?.();
  expect(create).toHaveBeenCalledExactlyOnceWith({
    parent: null,
    project: "garden",
  });
});

it("has no + where the person may only view", () => {
  const html = show([project("shed", "view"), project("garden", "admin")], []);
  expect(html).toContain("Project shed");
  expect(html).not.toContain("New page in Project shed");
  expect(html).toContain("New page in Project garden");
});

it("gives an empty project its heading and nothing else", () => {
  const html = show([project("shed"), project("garden")], [page("a", "shed")]);
  expect(html).not.toContain("No pages yet");
  expect(html.match(/role="treeitem"/g)).toHaveLength(1);
  // A wiki without any page still says so, once, above the projects.
  const none = show([project("shed"), project("garden")], []);
  expect(none.match(/No pages yet/g)).toHaveLength(1);
  expect(none.indexOf("No pages yet")).toBeLessThan(
    none.indexOf("Project shed"),
  );
});

it("steps from page to page over the empty projects", () => {
  const sections = buildSections(
    [page("a", "shed"), page("b", "kiln")],
    [project("top"), project("shed"), project("garden"), project("kiln")],
    "en",
  );
  expect(visibleRows(sections, new Set()).map(({ node }) => node.slug)).toEqual(
    ["a", "b"],
  );
});

it("shows no project among the search results", () => {
  const html = show(
    [project("kiln"), project("shed")],
    [page("a", "shed")],
    <SearchResults query="kiln" />,
  );
  expect(html).not.toContain("Project kiln");
  expect(html).not.toContain("Project shed");
});

it("follows the project list and keeps a project in place around its pages", () => {
  const [shed, garden, kiln] = ["shed", "garden", "kiln"].map((slug) =>
    project(slug),
  );
  const three = ["Project shed", "Project garden", "Project kiln"];
  // Its first page comes, its last page goes.
  expect(labels([shed, garden, kiln], [page("a", "garden")])).toEqual(three);
  expect(labels([shed, garden, kiln], [])).toEqual(three);
  // Renamed, then archived or closed to the person.
  const renamed = { ...garden, name: "Herb garden" };
  expect(labels([shed, renamed, kiln], [])).toEqual([
    "Project shed",
    "Herb garden",
    "Project kiln",
  ]);
  expect(labels([shed, kiln], [])).toEqual(["Project shed", "Project kiln"]);
});
