import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { t } from "@zack/i18n";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import { LanguageProvider, type PlainKey } from "../i18n";
import { useExpiryText } from "../tasks/expiry";
import { TaskExpiry } from "./TaskExpiry";

const now = vi.hoisted(() => ({
  me: {} as { tasksNeverExpire?: boolean },
  sent: [] as unknown[],
  change: undefined as ((value: boolean) => void) | undefined,
}));
vi.mock("../shell/data", () => ({ useMe: () => now.me }));
vi.mock("../lib/api", () => ({
  errorText: String,
  op: async (...call: unknown[]) => void now.sent.push(call),
}));
vi.mock("./Toggle", async (original) => {
  const { Toggle } = await original<typeof import("./Toggle")>();
  return {
    Toggle: (props: Parameters<typeof Toggle>[0]) => {
      now.change = props.onChange;
      return <Toggle {...props} />;
    },
  };
});

const languages = ["en", "de", "ru"] as const;
const show = (node: React.ReactNode, language: (typeof languages)[number]) =>
  renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <LanguageProvider language={language}>{node}</LanguageProvider>
    </QueryClientProvider>,
  );

function Hint({ of }: { of: PlainKey }) {
  return useExpiryText()(of);
}

beforeEach(() => {
  now.me = {};
  now.sent = [];
});

it("shows the switch with its explanation, off until somebody turns it on", () => {
  for (const language of languages) {
    const off = show(<TaskExpiry />, language);
    expect(off).toContain(t(language, "taskExpiry.title"));
    expect(off).toContain(t(language, "taskExpiry.hint"));
    expect(off).toContain('aria-checked="false"');
  }
  now.me = { tasksNeverExpire: true };
  expect(show(<TaskExpiry />, "en")).toContain('aria-checked="true"');
});

it("sends the choice", async () => {
  show(<TaskExpiry />, "en");
  now.change?.(true);
  await vi.waitFor(() =>
    expect(now.sent).toEqual([["task.expiry", { never: true }]]),
  );
});

it("announces an expiry in the backlog only where tasks expire", () => {
  for (const language of languages)
    for (const [usual, kept] of [
      ["nav.backlogHint", "taskExpiry.backlogHint"],
      ["webRoutes.backlogEmptyHint", "taskExpiry.backlogEmptyHint"],
    ] as const) {
      now.me = {};
      expect(show(<Hint of={usual} />, language)).toBe(t(language, usual));
      now.me = { tasksNeverExpire: true };
      expect(show(<Hint of={usual} />, language)).toBe(t(language, kept));
    }
  now.me = { tasksNeverExpire: true };
  expect(show(<Hint of="nav.backlog" />, "en")).toBe(t("en", "nav.backlog"));
});
