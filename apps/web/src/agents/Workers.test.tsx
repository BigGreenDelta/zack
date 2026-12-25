import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { opKey } from "../lib/api";
import { WorkerList } from "./Workers";

vi.mock("../shell/data", () => ({
  useMe: () => ({ id: "toni", handle: "toni", role: "owner", kind: "human" }),
  useActors: () => ({ agents: [], byId: new Map() }),
}));
vi.mock("../shell/shell-state", () => ({ useOpenTask: () => () => {} }));

it.each(["en", "de"] as const)(
  "sends people to the container guide, not to an install command (%s)",
  (language) => {
    const client = new QueryClient();
    client.setQueryData(opKey("worker.list", {}), []);
    client.setQueryData(opKey("worker.defaults", {}), {});
    const html = renderToStaticMarkup(
      <LanguageProvider language={language}>
        <QueryClientProvider client={client}>
          <WorkerList />
        </QueryClientProvider>
      </LanguageProvider>,
    );
    expect(html).not.toContain("runner install");
    expect(html).toMatch(/container/i);
    expect(html).toContain('href="/setup/runner.md"');
  },
);
