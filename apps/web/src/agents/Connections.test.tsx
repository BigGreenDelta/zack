import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { opKey } from "../lib/api";
import { Connections } from "./Connections";

vi.mock("../shell/data", () => ({
  useMe: () => ({ id: "robin", handle: "robin", role: "owner" }),
  useActors: () => ({ agents: [{ handle: "demo-agent", ownerId: "robin" }] }),
}));

it.each([
  { tokens: [{ lastUsedAt: "2026-12-10T09:00:00Z" }], empty: false },
  { tokens: [], empty: true },
  { tokens: undefined, empty: false },
])(
  "shows the empty state only when the agent has no tokens ($tokens)",
  ({ tokens, empty }) => {
    const client = new QueryClient();
    client.setQueryData(opKey("connection.list", {}), []);
    client.setQueryData(opKey("token.list", { actor: "demo-agent" }), tokens);
    const html = renderToStaticMarkup(
      <LanguageProvider language="de">
        <QueryClientProvider client={client}>
          <Connections />
        </QueryClientProvider>
      </LanguageProvider>,
    );

    expect(html.includes("Noch nichts verbunden")).toBe(empty);
  },
);
