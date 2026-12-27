import { QueryClient } from "@tanstack/react-query";
import { translator } from "@zack/i18n";
import { expect, it, vi } from "vitest";
import { taskIndexQuery } from "./key-index";
import { blockerText } from "./labels";
import { taskId } from "./model";

const { read } = vi.hoisted(() => ({ read: vi.fn() }));
vi.mock("../lib/api", () => ({ op: read }));

it("uses only the current reader's keys, including for blockers beyond the first page", async () => {
  const client = new QueryClient();
  const row = { num: 907, id: "x", title: "Plan", key: "HOME-12" };
  read
    .mockResolvedValueOnce(Array(500).fill({ num: 1, id: "a", key: "Z-1" }))
    .mockResolvedValueOnce([row]);
  const index = await client.query(taskIndexQuery);
  expect(read).toHaveBeenLastCalledWith(
    "task.list",
    expect.objectContaining({ offset: 500 }),
  );
  expect(taskId(index.byId.x)).toBe("HOME-12");
  expect(
    blockerText(
      translator("en"),
      { blocker: null, blockedBy: [907, 2] },
      (n) => index.keys[n] ?? taskId(n),
    ),
  ).toContain("HOME-12, Z-2");
  read.mockResolvedValueOnce([]);
  const hidden = await new QueryClient().query(taskIndexQuery);
  expect(hidden.keys[907]).toBeUndefined();
  expect(taskId({ num: 907 })).toBe("Z-907");
});
