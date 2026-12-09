import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { TaskRow, when } from "./parts";

vi.mock("../shell/data", () => ({
  useProjects: () => ({ hue: () => undefined }),
}));
vi.mock("../shell/shell-state", () => ({ useOpenTask: () => vi.fn() }));

afterEach(() => vi.useRealTimers());

it("shows the year of an older meeting and its task while omitting the current year", () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 11, 9));
  const old = new Date(2025, 11, 8, 10).toISOString();
  const current = new Date(2026, 11, 8, 10).toISOString();
  const task = { num: 1, title: "Check Aster notes", assignee: null };
  const render = (dueOn: string) =>
    renderToStaticMarkup(
      <LanguageProvider language="de">
        <TaskRow task={{ ...task, dueOn }} />
      </LanguageProvider>,
    );

  expect.soft(when(old, "de")).toBe("Mo, 8. Dez. 2025, 10:00");
  expect.soft(when(current, "de")).toBe("Di, 8. Dez., 10:00");
  expect.soft(when(old, "en")).toBe("Mon, 8 Dec 2025, 10:00");
  expect.soft(render("2025-12-08")).toContain("bis 8. Dez. 2025");
  expect(render("2026-12-08")).not.toContain("2026");
});
