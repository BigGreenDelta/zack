import type { Editor } from "@tiptap/core";
import { afterEach, expect, it, vi } from "vitest";
import { parseMarkdown } from "./extensions";
import { useSharedMarkdown } from "./useSharedMarkdown";

vi.mock("./useWikiEditor", () => ({ applyMarkdown: vi.fn() }));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useCallback: (fn: unknown) => fn,
  useRef: (current: unknown) => ({ current }),
  useState: (value: unknown) => [
    typeof value === "function" ? value() : value,
    vi.fn(),
  ],
  useEffect: (run: () => void) => run(),
}));

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function usePage(
  write: Parameters<typeof useSharedMarkdown<string>>[0]["write"],
) {
  vi.stubGlobal(
    "document",
    Object.assign(new EventTarget(), { visibilityState: "hidden" }),
  );
  vi.stubGlobal("window", new EventTarget());
  const doc = { toJSON: () => parseMarkdown("body") };
  const editor = { state: { doc } } as Editor;
  return useSharedMarkdown<string>({
    editor,
    initial: "body",
    value: "body",
    text: String,
    version: String,
    write,
  }).save;
}

it("does not announce a save on hiding an untouched page", () => {
  const write = vi.fn(async () => null);
  usePage(write);
  document.dispatchEvent(new Event("visibilitychange"));
  expect(write).not.toHaveBeenCalled();
});

it.each(["retry", "stale"])(
  "waits longer between %s attempts",
  async (reason) => {
    vi.useFakeTimers();
    const times: number[] = [];
    const save = usePage(async () => {
      times.push(Date.now());
      if (times.length === 4) return { saved: "body" };
      return reason === "retry" ? "retry" : { stale: "body" };
    });
    const start = Date.now();
    const done = save();
    await vi.runAllTimersAsync();
    await done;
    expect(times.map((t) => t - start)).toEqual([0, 100, 300, 600]);
  },
);

it("retries against new text immediately but stops after five races", async () => {
  vi.useFakeTimers();
  const times: number[] = [];
  const save = usePage(async () => {
    times.push(Date.now());
    if (times.length > 5) return null;
    return { stale: `revision ${times.length}` };
  });
  const done = save();
  await vi.runAllTimersAsync();
  await done;
  expect(times).toHaveLength(5);
  expect(times.at(-1)).toBe(times[0]);
});
