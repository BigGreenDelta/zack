import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../../i18n";
import type { TaskDetail } from "../../tasks/model";
import { Suggestions } from "../../tasks/panel/Comments";
import type { Card } from "../contract";
import type { InboxItem } from "../model";
import { cardType } from "./task.card";

const suggestion = {
  id: "edit",
  author: "Robin",
  kind: "suggestion",
  patch: { title: "Review the launch notes", base: { title: "Draft notes" } },
};
vi.mock("@tanstack/react-query", async (original) => ({
  ...(await original<typeof import("@tanstack/react-query")>()),
  useQuery: () => ({ data: [suggestion] }),
  useMutation: () => ({}),
  useQueryClient: () => ({}),
}));
vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<typeof import("@tanstack/react-router")>()),
  useNavigate: () => vi.fn(),
}));
vi.mock("../../shell/data", () => ({
  useActors: () => ({ byHandle: new Map() }),
  useMe: () => ({ handle: "Alex" }),
}));
vi.mock("../../shell/shell-state", () => ({ useOpenTask: () => vi.fn() }));
vi.mock("../../tasks/actions", () => ({ useTaskActions: () => ({}) }));

const task = { num: 1, title: "Publish the release notes" } as TaskDetail;
const item = {
  ...suggestion,
  task: task.num,
  title: task.title,
  card: "suggestion:edit",
  commentId: suggestion.id,
  createdAt: "2026-06-01T08:00:00Z",
  suggestionConflict: true,
} as unknown as InboxItem;
let cards: Card[] = [];
function Capture({ row = item }: { row?: InboxItem }) {
  cards = cardType.useCards([row], { pickAssignee: async () => undefined });
  return <Suggestions task={task} />;
}

it.each([
  ["en", "The suggestion no longer fits.", "Discard"],
  ["de", "Der Vorschlag passt nicht mehr.", "Verwerfen"],
  ["ru", "Предложение больше не подходит.", "Отклонить"],
] as const)(
  "offers only Discard on both cards when the task has diverged (%s)",
  (language, warning, discard) => {
    const html = renderToStaticMarkup(
      <LanguageProvider language={language}>
        <Capture />
      </LanguageProvider>,
    );
    expect(html).toContain(warning);
    expect(html).toContain(discard);
    expect(html.match(/<button/g)).toHaveLength(1);
    expect(cards[0].ask).toBe(warning);
    expect(cards[0].options.map((option) => option.label)).toEqual([discard]);
  },
);

it("shows only the remaining description on a partly matched inbox card", () => {
  const body = "Include the release date and a link to the changelog.";
  const row = {
    ...item,
    patch: { ...suggestion.patch, title: task.title, body },
    suggestionPending: { body },
    suggestionConflict: false,
  };
  renderToStaticMarkup(
    <LanguageProvider language="en">
      <Capture row={row} />
    </LanguageProvider>,
  );
  expect(cards[0].title).toBe(task.title);
  expect(cards[0].body).toBe(body);
});
