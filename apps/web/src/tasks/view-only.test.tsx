import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { opKey } from "../lib/api";
import type { TaskDetail } from "./model";
import { RowTitle, TaskCheck } from "./row";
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
      ["garden", { slug: "garden", name: "Garden", tier: "firma" }],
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
