import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { ApiError, opKey } from "../lib/api";
import type { TaskDetail } from "./model";
import { RowTitle, TaskCheck } from "./row";
import { FullPage } from "./TaskDisplay";
import { PanelBody } from "./TaskPanel";
import { ViewTask } from "./ViewTask";

vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<object>()),
  useNavigate: () => () => {},
  Link: ({ children }: { children?: unknown }) => (
    <a href="/">{children as never}</a>
  ),
}));
vi.mock("../shell/data", async (original) => ({
  ...(await original<object>()),
  useProjects: () => ({
    list: [],
    byId: new Map(),
    bySlug: new Map([
      [
        "garden",
        { slug: "garden", name: "Garden", tier: "firma", level: "view" },
      ],
    ]),
    hue: () => undefined,
  }),
  useMe: () => ({ kind: "human", role: "member", handle: "lea" }),
  useActors: () => ({
    list: [],
    humans: [],
    agents: [],
    byHandle: new Map(),
    byId: new Map(),
  }),
}));

const task = {
  num: 12,
  title: "Water the beds",
  body: "Every second evening.",
  status: "todo",
  assignee: null,
  creator: "toni",
  project: "garden",
  priority: "high",
  weight: "easy",
  links: [],
  tags: ["summer"],
  options: ["Hose", "Can"],
  customFields: {},
  clarifications: [],
  stand: { next: "Buy a hose", at: "2026-01-02T00:00:00Z", current: true },
  time: { running: [], seconds: 0 },
  timing: [],
} as unknown as TaskDetail;

it("shows a task to be viewed with everything to read and nothing to write", () => {
  const client = new QueryClient();
  client.setQueryData(opKey("field.list", {}), []);
  client.setQueryData(opKey("comment.list", { id: 12 }), []);
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <LanguageProvider language="en">
        <ViewTask task={task} header={null} />
      </LanguageProvider>
    </QueryClientProvider>,
  );
  for (const text of [
    "You can view this project, not change it.",
    "Water the beds",
    "Every second evening.",
    "Buy a hose",
    "Garden",
    "#summer",
    "Hose",
  ])
    expect(html).toContain(text);
  expect(html).not.toMatch(/<(input|textarea|select)/);
  // Copying the hand-off and unfolding the history: both only read.
  expect(html.match(/<button/g)).toHaveLength(2);
});

it("makes the ring a button only where the task may be completed", () => {
  const ring = (onClick?: () => void) =>
    renderToStaticMarkup(
      <TaskCheck status="todo" label="Mark done" onClick={onClick} />,
    );
  expect(ring(() => {})).toContain("<button");
  expect(ring()).not.toContain("<button");
});

it("shows one current key in list rows and their links", () => {
  const row = {
    task: { num: 299, key: "HOME-12", title: "Garden" },
    href: "/tasks/HOME-12",
  } as Parameters<typeof RowTitle>[0]["row"];
  const html = renderToStaticMarkup(<RowTitle row={row} className="" />);
  expect(html).toContain('href="/tasks/HOME-12"');
  expect(html).toContain(">HOME-12<");
  expect(html).not.toContain("299");
});

it.each([
  ["not_found", true],
  ["forbidden", true],
  ["internal", false],
] as const)("handles cached task data after %s", async (code, gone) => {
  const client = new QueryClient();
  const queryKey = opKey("task.get", { id: task.num });
  client.setQueryData(queryKey, task);
  await client.prefetchQuery({
    queryKey,
    queryFn: () => Promise.reject(new ApiError(code, "Refresh failed")),
  });
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <LanguageProvider language="en">
        <FullPage.Provider value>
          <PanelBody num={task.num} />
        </FullPage.Provider>
      </LanguageProvider>
    </QueryClientProvider>,
  );
  expect(html.includes("This task was not found.")).toBe(gone);
  expect(html.includes(task.title)).toBe(!gone);
});

it("renders both link directions and blockers without subscribing to the task index", () => {
  const client = new QueryClient();
  const linked: TaskDetail = {
    ...task,
    blockedBy: [23],
    blockedByKeys: ["HOME-1"],
    links: [
      {
        id: "incoming",
        kind: "blocks",
        from: 23,
        fromKey: "HOME-1",
        to: task.num,
        fromStatus: "todo",
        toStatus: "todo",
      },
      {
        id: "outgoing",
        kind: "blocks",
        from: task.num,
        to: 24,
        toKey: "HOME-2",
        fromStatus: "todo",
        toStatus: "todo",
      },
    ],
  };
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <LanguageProvider language="en">
        <ViewTask task={linked} header={null} />
      </LanguageProvider>
    </QueryClientProvider>,
  );
  expect(html.match(/HOME-1/g)).toHaveLength(2);
  expect(html).toContain(">HOME-2<");
  expect(client.getQueryState(["op", "task.index"])).toBeUndefined();
});
