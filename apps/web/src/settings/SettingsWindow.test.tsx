import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { SettingsWindow } from "./SettingsWindow";

const now = vi.hoisted(() => ({
  me: { role: "owner", kind: "human" },
  settings: undefined as unknown,
}));
vi.mock("../shell/data", () => ({ useMe: () => now.me }));
vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<object>()),
  useRouter: () => ({}),
  useSearch: () => now.settings,
  useLocation: () => undefined,
  Link: ({
    search,
    to: _to,
    ...props
  }: {
    search?: (previous: object) => { settings: string };
    to: string;
  }) => (
    <a href={search ? `?settings=${search({}).settings}` : "/"} {...props} />
  ),
}));
// What a section holds has its own tests; here it says which one is shown.
vi.mock("./Settings", () => ({
  SettingsBody: ({ only }: { only: string }) => <p>shows {only}</p>,
}));
vi.mock("../groups/GroupsScreen", () => ({
  GroupsScreen: () => <p>shows groups</p>,
}));

const show = (settings?: unknown) => {
  now.settings = settings;
  return renderToStaticMarkup(
    <LanguageProvider language="en">
      <QueryClientProvider client={new QueryClient()}>
        <SettingsWindow close={() => {}} search={{ current: null }} />
      </QueryClientProvider>
    </LanguageProvider>,
  );
};
const links = (html: string) =>
  [...html.matchAll(/href="\?settings=([\w-]+)"/g)].map(([, id]) => id);
const own = ["profile", "language", "notifications", "telegram", "device"];

beforeEach(() => {
  now.me = { role: "owner", kind: "human" };
});

it("lists all sections for the workspace owner, each with its address", () => {
  const html = show(true);
  expect(links(html)).toEqual([
    ...own,
    "groups",
    "areas",
    "agent-rules",
    "telegram-bot",
    "background-ai",
    "meetings",
    "tasks",
  ]);
  expect(html).toContain("shows profile");
});

it("shows the section of the address", () => {
  const html = show("groups");
  expect(html).toContain("shows groups");
  expect(html).toMatch(/data-section="groups"[^>]*aria-current="page"/);
  expect(html.match(/aria-current/g)).toHaveLength(1);
});

it("keeps the section links out of reach of the search, which takes Enter", () => {
  const html = show(true);
  const depth = (part: string) =>
    (part.match(/<div\b/g)?.length ?? 0) -
    (part.match(/<\/div>/g)?.length ?? 0);
  // From the start of the search to the links every box is closed again.
  const between = html.slice(
    html.lastIndexOf("<div", html.indexOf('cmdk-root=""')),
    html.indexOf("<nav"),
  );
  expect(between).toContain("cmdk-input");
  expect(depth(between)).toBe(0);
});

it("shows a member their own sections, also with an owner's address", () => {
  now.me = { role: "member", kind: "human" };
  const html = show("groups");
  expect(links(html)).toEqual(own);
  expect(html).toContain("shows profile");
  expect(html).not.toContain("shows groups");
});
