import { expect, it } from "vitest";
import { applyBatch } from "./batch";
import { emptySelection, selectTask } from "./selection";

it("keeps an anchor while extending and shrinking across groups", () => {
  let state = emptySelection;
  for (const [gesture, id, expected] of [
    ["open", 4, []],
    ["range", 7, [4, 2, 7]],
    ["range", 2, [4, 2]],
    ["toggle", 4, [2]],
    ["all", 2, [4, 2, 7, 9]],
  ] as const) {
    state = selectTask(state, [4, 2, 7, 9], id, gesture);
    expect(state.ids).toEqual(expected);
  }
  expect(selectTask(state, [9, 4], 4, "toggle").ids).toEqual([9]);
});

it("retains the successful receipts for a single reverse-order undo", async () => {
  const jobs = [4, 2, 7].map((id) => ({
    num: id,
    step: () => ({
      name: "task.status" as const,
      input: { id, status: "backlog" as const },
    }),
  }));
  const changed = new Set<string>();
  const result = await applyBatch(jobs, async (op) => {
    const id = String((op.input as { id: number }).id);
    if (id === "2") throw new Error("conflict");
    changed.add(id);
    return { events: [id] };
  });
  expect(result.changed).toEqual([4, 7]);
  expect(result.failures[0].num).toBe(2);
  expect(result.failures).toHaveLength(1);
  expect(result.events.toReversed()).toEqual(["7", "4"]);
  for (const id of result.events.toReversed()) changed.delete(id);
  expect(changed.size).toBe(0);
});

it("keeps unchanged backlog rows out of the changed count and undo receipt", async () => {
  const jobs = [4, 7].map((num) => ({
    num,
    step: () => ({
      name: "task.status" as const,
      input: { id: num, status: "backlog" as const },
    }),
  }));
  expect(await applyBatch(jobs, async () => ({ events: [] }))).toEqual({
    changed: [],
    events: [],
    failures: [],
  });
});
