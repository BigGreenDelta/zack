import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../../i18n";
import type { Card } from "../contract";
import type { InboxItem } from "../model";
import { cardType } from "./page-suggestions.card";

const suggestion = (id: string) => ({
  id,
  author: "helper",
  authorKind: "agent",
  reason: null,
  shown: `shown-${id}`,
  pageChanged: false,
  merges: null,
  fields: [{ field: "title", before: "Kiln", after: `Kiln ${id}` }],
});
vi.mock("@tanstack/react-query", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-query")>()),
  useQueries: () => [
    {
      data: { title: "Kiln", suggestions: ["one", "two"].map(suggestion) },
      isError: false,
    },
  ],
}));
vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  useNavigate: () => vi.fn(),
}));
vi.mock("../../wiki/suggestions", () => ({
  useDecideSuggestion: () => vi.fn(),
}));

let cards: Card[] = [];
const rows = [
  {
    card: "page:kiln",
    createdAt: "2026-06-01T08:00:00.000Z",
    meta: { kind: "doc_suggestions", doc: "kiln", docTitle: "Kiln" },
  } as unknown as InboxItem,
];
function Capture() {
  cards = cardType.useCards(rows, { pickAssignee: async () => undefined });
  return null;
}

it("cannot decide a suggestion that was not on screen yet", () => {
  renderToStaticMarkup(
    <LanguageProvider language="en">
      <Capture />
    </LanguageProvider>,
  );
  expect(
    cards[0].options.map(({ label, disabled }) => [label, !!disabled]),
  ).toEqual([
    ["Accept", true],
    ["Discard", true],
    ["Next one", false],
    ["Open page", false],
  ]);
});
