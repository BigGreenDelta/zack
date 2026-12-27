import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { opQuery } from "../lib/api";
import { shellQueries } from "../shell/data";
import { Palette } from "./CommandPalette";

vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  useNavigate: () => vi.fn(),
  useSearch: () => ({}),
  useLocation: () => "/wiki",
}));
vi.mock("../lib/part", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../lib/part")>()),
  typedEarly: () => "kiln",
}));
vi.mock("../shell/shell-state", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../shell/shell-state")>()),
  useShell: () => ({}),
  useOpenTask: () => vi.fn(),
}));
vi.mock("../time/Timer", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../time/Timer")>()),
  useTimer: () => ({}),
}));
vi.mock("../shell/areas", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../shell/areas")>()),
  useAreaOn: () => true,
  usePlaceVisible: () => () => true,
}));

const records = {
  tasks: [],
  projects: [],
  docs: [{ slug: "kiln", title: "Page about the kiln", project: null }],
  ideas: [],
  assets: [],
  wins: [],
  actors: [],
  timeline: [],
  passages: [],
  saved: [],
};
const chat = {
  id: "1",
  title: "Chat about the kiln",
  at: "2026-06-01 10:00:00+00",
};

it("shows the pages while the saved chats are still on their way", () => {
  const client = new QueryClient();
  client.setQueryData(shellQueries.me.queryKey, {
    id: "1",
    handle: "ada",
    role: "owner",
  } as never);
  const answer = (part: "records" | "saved", data: object) =>
    client.setQueryData(
      opQuery("palette.search", { query: "kiln", limit: 6, part }).queryKey,
      { ...records, ...data } as never,
    );
  const html = () =>
    renderToStaticMarkup(
      <LanguageProvider language="en">
        <QueryClientProvider client={client}>
          <Palette close={() => {}} />
        </QueryClientProvider>
      </LanguageProvider>,
    );
  answer("records", {});
  expect(html()).toContain("Page about the kiln");
  expect(html()).not.toContain("Chat about the kiln");
  answer("saved", { docs: [], saved: [chat] });
  const both = html();
  expect(both.indexOf("Page about the kiln")).toBeGreaterThan(0);
  expect(both.indexOf("Chat about the kiln")).toBeGreaterThan(
    both.indexOf("Page about the kiln"),
  );
});
