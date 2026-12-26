import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { opKey } from "../lib/api";
import {
  applyChanges,
  cachedPages,
  docsQuery,
  draftPage,
  patchPages,
  refreshPages,
} from "./all-pages";
import type { DocItem } from "./model";

const { op } = vi.hoisted(() => ({ op: vi.fn() }));
vi.mock("../lib/api", async (original) => ({
  ...(await original<object>()),
  op,
}));
const page = (id: string, title = id) => ({ id, slug: id, title }) as DocItem;
const after = (id: string, before: string | null, title?: string) => ({
  ...page(id, title),
  after: before,
});
const names = (pages: DocItem[]) => pages.map(({ title }) => title).join(" ");
const abcd = ["a", "b", "c", "d"].map((id) => page(id));

it("puts changed pages in their new place", () => {
  expect(names(applyChanges(abcd, [], ["b"]))).toBe("a c d");
  expect(
    names(applyChanges(abcd, [after("n", "c"), after("m", "n")], [])),
  ).toBe("a b c n m d");
  expect(
    names(
      applyChanges(
        abcd,
        [after("d", null, "D"), after("x", "d"), after("a", "c", "A")],
        ["b"],
      ),
    ),
  ).toBe("D x c A");
  expect(applyChanges(abcd, [], [])).toBe(abcd);
});

let client: QueryClient;
let stop: () => void;
beforeEach(() => {
  vi.stubGlobal("window", {});
  vi.useFakeTimers();
  client = new QueryClient();
  op.mockReset();
  op.mockResolvedValueOnce({ stamp: "1", pages: abcd });
  stop = new QueryObserver(client, docsQuery).subscribe(() => {});
});
afterEach(() => {
  stop();
  client.clear();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
const same = { stamp: "1", pages: null, changed: [], gone: [] };
const live = () => client.invalidateQueries({ queryKey: ["op"] });

it("asks once a second at most while changes keep coming in", async () => {
  await vi.advanceTimersByTimeAsync(0);
  expect(names(cachedPages(client))).toBe("a b c d");
  op.mockResolvedValue(same);
  for (let i = 0; i < 30; i++) {
    void live();
    await vi.advanceTimersByTimeAsync(100);
  }
  await vi.advanceTimersByTimeAsync(2000);
  expect(op.mock.calls.length).toBeLessThanOrEqual(5);
  expect(op).toHaveBeenLastCalledWith("doc.tree", {
    show: "pages",
    known: "1",
  });
});

it("does not wait after one's own change", async () => {
  await vi.advanceTimersByTimeAsync(0);
  op.mockResolvedValue(same);
  void live();
  await vi.advanceTimersByTimeAsync(10);
  expect(op).toHaveBeenCalledTimes(1);
  await refreshPages(client);
  expect(op).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(3000);
  expect(op).toHaveBeenCalledTimes(2);
});

it("puts the server's changes on the server's list, not on the shown one", async () => {
  await vi.advanceTimersByTimeAsync(0);
  const restore = patchPages(client, (pages) => pages.slice(2));
  expect(names(cachedPages(client))).toBe("c d");
  op.mockResolvedValue({
    ...same,
    stamp: "2",
    changed: [after("n", "b")],
  });
  await refreshPages(client);
  expect(names(cachedPages(client))).toBe("a b n c d");
  restore();
  expect(names(cachedPages(client))).toBe("a b c d");
  // The way back names its own list again.
  void client.invalidateQueries({ queryKey: opKey("doc.list") });
  await vi.advanceTimersByTimeAsync(1000);
  expect(op).toHaveBeenLastCalledWith("doc.tree", {
    show: "pages",
    known: "1",
  });
});

it("locates a reminder's page in the resting tree after a rename", async () => {
  await vi.advanceTimersByTimeAsync(1100);
  op.mockResolvedValueOnce(same).mockResolvedValueOnce({
    stamp: "2",
    pages: [page("resting")],
  });
  expect((await draftPage(client, "resting"))?.slug).toBe("resting");
  expect(op).toHaveBeenLastCalledWith("doc.tree", { show: "resting" });
});
