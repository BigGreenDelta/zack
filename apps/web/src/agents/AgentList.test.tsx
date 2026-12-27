import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { opKey } from "../lib/api";
import { AgentList } from "./AgentList";

vi.mock("../shell/data", () => ({
  useMe: () => ({ id: "ada", role: "owner", kind: "human" }),
  useActors: () => ({ byId: new Map() }),
}));
vi.mock("@tanstack/react-router", () => ({ useNavigate: () => () => {} }));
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
