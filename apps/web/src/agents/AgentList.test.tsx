import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { opKey } from "../lib/api";
import { AgentList } from "./AgentList";

const viewer = vi.hoisted(() => ({
  id: "ada",
  handle: "ada",
  role: "owner",
  kind: "human",
}));
vi.mock("../shell/data", () => ({
  useMe: () => viewer,
  useActors: () => ({ byId: new Map() }),
}));
vi.mock("@tanstack/react-router", () => ({
  useNavigate: () => () => {},
  useLocation: () => "",
}));
vi.mock("../keyboard/registry", () => ({
  useShortcut: () => {},
  useMac: () => false,
}));
vi.mock("../groups/AgentProjects", () => ({ AgentProjects: () => null }));
vi.mock("./Tokens", () => ({ Tokens: () => null }));
vi.mock("./Workers", () => ({ WorkerDelivery: () => null }));
vi.mock("../ui/Menu", () => ({
  Menu: ({ items }: { items: { label: string }[] }) =>
    items.map((item) => item.label).join(" "),
}));

it.each([null, "mia"])("offers Rename only with an owner (%s)", (ownerId) => {
  const client = new QueryClient();
  client.setQueryData(opKey("actor.list", { kind: "agent", disabled: true }), [
    { id: "desk", handle: "desk", name: "Desk", ownerId, disabledAt: "today" },
  ]);
  const html = renderToStaticMarkup(
    <LanguageProvider language="en">
      <QueryClientProvider client={client}>
        <AgentList requested={false} />
      </QueryClientProvider>
    </LanguageProvider>,
  );
  expect(html).toContain("Desk");
  expect(html.includes("Rename")).toBe(Boolean(ownerId));
});

it.each(["member", "owner"])("groups sign-ins by agent for a %s", (role) => {
  viewer.role = role;
  const client = new QueryClient();
  client.setQueryData(opKey("actor.list", { kind: "agent", disabled: true }), [
    { id: "a", handle: "sun-ada", name: "Sun", ownerId: "ada" },
    { id: "b", handle: "sky-ada", name: "Sky", ownerId: "ada" },
    { id: "c", handle: "moon-mia", name: "Moon", ownerId: "mia" },
  ]);
  const row = {
    agent: "sun-ada",
    owner: "ada",
    access: "work",
    agentWakeEnabled: true,
    createdAt: "2026-12-09T12:00:00Z",
    hooks: { codex: "review" },
    capabilities: [],
  };
  client.setQueryData(opKey("connection.list", {}), [
    {
      ...row,
      id: "a1",
      client: "Codex on fern",
      expiresAt: "2027-03-20T12:00:00Z",
      capabilities: ["Sample"],
    },
    {
      ...row,
      id: "c1",
      client: "Codex on birch",
      agent: "moon-mia",
      owner: "mia",
    },
    {
      ...row,
      id: "a2",
      client: "Codex on pine",
      signInName: "Evening shift",
      access: "read",
      wakeStatus: "active",
    },
    { ...row, id: "a3", client: "Claude Code on maple" },
  ]);
  const html = renderToStaticMarkup(
    <LanguageProvider language="en">
      <QueryClientProvider client={client}>
        <AgentList requested={false} />
      </QueryClientProvider>
    </LanguageProvider>,
  );
  const cards = html.match(/<article.*?<\/article>/gs) ?? [];
  expect(cards).toHaveLength(role === "owner" ? 3 : 2);
  const [sun = "", sky, moon] = cards;
  expect(sun.match(/<details id="connection-/g)).toHaveLength(3);
  expect(sun.match(/Wake this agent/g)).toHaveLength(1);
  expect(sun.match(/Also starts tasks assigned by others/g)).toHaveLength(1);
  expect(sun.match(/Wake sessions on this machine/g)).toHaveLength(3);
  const [signIns, settings] = sun.split("Agent settings");
  expect(signIns).toContain("Waker active");
  expect(signIns).not.toContain("Wake this agent");
  expect(settings).toContain("Wake this agent");
  expect(settings).not.toContain("Wake sessions on this machine");
  const [fern = "", pine] = sun.match(/<details.*?<\/details>/gs) ?? [];
  expect(fern).toContain("Sample");
  expect(pine).not.toContain("Sample");
  expect(pine).toContain("Rename");
  expect(pine).toContain("Evening shift");
  expect(pine).not.toContain("pine");
  const summary = fern.split("</summary>")[0];
  expect(summary).toContain("Codex on fern");
  expect(summary).toContain("until 20 Mar");
  expect(summary).toContain("not used yet");
  expect(summary).toContain("Collaborate");
  const detail = fern.split("</summary>")[1];
  expect(detail).toContain("connected ");
  expect(detail).not.toContain("fern");
  expect(detail).not.toContain("not used yet");
  expect(sky).toContain("Agent settings");
  expect(sky).toContain("No sign-ins yet");
  expect(sky).not.toContain("Wake this agent");
  expect(html.match(/Disconnect all/g)).toHaveLength(1);
  expect(html.indexOf("Disconnect all")).toBeGreaterThan(
    html.lastIndexOf("</article>"),
  );
  if (role === "owner") {
    expect(moon).toContain("Codex on birch");
    expect(moon).toContain("Disconnect");
    expect(moon).toContain("Also starts tasks assigned by others");
    expect(moon).not.toContain("Wake");
  } else expect(html).not.toContain("birch");
});

it.each([
  ["en", "Built into Zack. Signs suggestions from background AI."],
  ["de", "Gehört zu Zack. Unterschreibt Vorschläge der Hintergrund-KI."],
] as const)(
  "shows only the built-in name and explanation in %s",
  (language, text) => {
    viewer.role = "owner";
    const client = new QueryClient();
    client.setQueryData(
      opKey("actor.list", { kind: "agent", disabled: true }),
      [
        {
          id: "ai",
          kind: "agent",
          handle: "zack-ai-other",
          name: "Zack AI",
          ownerId: null,
        },
      ],
    );
    client.setQueryData(opKey("connection.list", {}), []);
    const html = renderToStaticMarkup(
      <LanguageProvider language={language}>
        <QueryClientProvider client={client}>
          <AgentList requested={false} />
        </QueryClientProvider>
      </LanguageProvider>,
    );
    const card = html.match(/<article.*?<\/article>/s)?.[0] ?? "";
    expect(card.replace(/<[^>]+>/g, "")).toBe(`Zack AI${text}`);
    expect(card).not.toMatch(/button|details|input/);
  },
);
