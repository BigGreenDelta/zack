import { expect, it, vi } from "vitest";
import type { Project } from "../tasks/model";
import { canLiftProject, planPlacement, savePlacement } from "./placement";

it("refuses self, cycles and a third level", () => {
  const root = { id: "root", parentId: null } as Project;
  const child = { id: "child", parentId: "root" } as Project;
  const other = { id: "other", parentId: null } as Project;
  const list = [root, child, other];
  for (const [a, b] of [
    [root, root],
    [root, child],
    [root, other],
    [other, child],
  ] as const)
    expect(planPlacement(list, a, b, "inside").refused).toBe(
      "webProjects.moveDepth",
    );
});
it("blocks a second lift until the write settles, including a failure", async () => {
  const deferred = Promise.withResolvers<void>();
  const write = vi.fn(() => deferred.promise);
  const first = savePlacement("p", write);
  await savePlacement("p", write);
  expect(write).toHaveBeenCalledTimes(1);
  expect(canLiftProject("p")).toBe(false);
  deferred.reject(new Error("offline"));
  await expect(first).rejects.toThrow("offline");
  expect(canLiftProject("p")).toBe(true);
});
