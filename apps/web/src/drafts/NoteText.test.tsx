import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { LanguageProvider } from "../i18n";
import { MarkedTitle, NoteText } from "./NoteText";

it("keeps the draft mark outside a shortened contact or idea title", () => {
  const title = "A long name ".repeat(10);
  const html = renderToStaticMarkup(
    <LanguageProvider language="en">
      <MarkedTitle title={title} show />
    </LanguageProvider>,
  );
  expect(html).toContain(`class="truncate">${title}</span>`);
  expect(html).toMatch(/<span class="[^"]*shrink-0[^"]*">Text draft<\/span>/);
});

it("hides an empty asset heading from readers and keeps it for published text", () => {
  const show = (text: string) =>
    renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <NoteText
          kind="asset"
          label="Notes"
          heading={<h3>Notes</h3>}
          text={text}
          id="asset"
          readOnly
        />
      </QueryClientProvider>,
    );
  expect(show("   ")).toBe("");
  expect(show("Water plants")).toContain("<h3>Notes</h3>");
});
