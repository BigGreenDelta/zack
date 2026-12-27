import { QueryClient } from "@tanstack/react-query";
import { translator } from "@zack/i18n";
import { expect, it, vi } from "vitest";
import { taskIndexQuery } from "./key-index";
import { blockerText } from "./labels";
import { taskId } from "./model";

const { read } = vi.hoisted(() => ({ read: vi.fn() }));
vi.mock("../lib/api", () => ({ op: read }));

it("uses only the current reader's keys, including tasks beyond the first page", async () => {
  const client = new QueryClient();
  const row = { num: 907, id: "x", title: "Plan", key: "HOME-12" };
  read
    .mockResolvedValueOnce(Array(500).fill({ num: 1, id: "a", key: "Z-1" }))
    .mockResolvedValueOnce([row]);
  const index = await client.query(taskIndexQuery);
  expect(read).toHaveBeenLastCalledWith(
    "task.list",
    expect.objectContaining({ offset: 500 }),
    expect.any(AbortSignal),
  );
  expect(taskId(index.byId.x)).toBe("HOME-12");
  read.mockResolvedValueOnce([]);
  const hidden = await new QueryClient().query(taskIndexQuery);
  expect(hidden.byNum[907]).toBeUndefined();
  expect(taskId({ num: 907 })).toBe("Z-907");
});

it("uses the blocker keys on the row and falls back to permanent numbers", () => {
  const row = { blocker: null, blockedBy: [907, 2] };
  expect(
    blockerText(translator("en"), {
      ...row,
      blockedByKeys: ["HOME-12", "Z-2"],
    }),
  ).toContain("HOME-12, Z-2");
  expect(blockerText(translator("en"), row)).toContain("Z-907, Z-2");
});

it("aborts the pending index request and stops before another page", async () => {
  const client = new QueryClient();
  const first = Promise.withResolvers<unknown[]>();
  read.mockClear().mockReturnValueOnce(first.promise);
  const pending = client.query(taskIndexQuery);
  const signal = read.mock.calls[0][2] as AbortSignal;
  const failed = expect(pending).rejects.toThrow();
  await client.cancelQueries({ queryKey: taskIndexQuery.queryKey });
  expect(signal.aborted).toBe(true);
  first.resolve(Array(500).fill({ num: 1, id: "a" }));
  await failed;
  expect(read).toHaveBeenCalledTimes(1);
});
