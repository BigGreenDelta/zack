import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { opQuery } from "../lib/api";
import { shellQueries } from "../shell/data";
import { docsQuery } from "./actions";
import { SearchResults } from "./DocTree";

vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  useNavigate: () => vi.fn(),
  Link: ({ children }: { children: ReactNode }) => <a href="/">{children}</a>,
}));

it("lists every page the server found, also one without a snippet", () => {
  const client = new QueryClient();
  client.setQueryData(docsQuery.queryKey, { stamp: "", pages: [] });
  client.setQueryData(shellQueries.projects.queryKey, []);
  client.setQueryData(
    opQuery("search", { query: "kiln", limit: 20 }).queryKey,
    {
      docs: [
        { slug: "glaze", title: "Glaze notes", snippet: "The kiln is hot." },
        { slug: "firing", title: "Firing plan", snippet: null },
      ],
    } as never,
  );
  const html = renderToStaticMarkup(
    <LanguageProvider language="en">
      <QueryClientProvider client={client}>
        <SearchResults query="kiln" />
      </QueryClientProvider>
    </LanguageProvider>,
  );
  expect(html).toContain("Glaze notes");
  expect(html).toContain("The kiln is hot.");
  expect(html).toContain("Firing plan");
});
