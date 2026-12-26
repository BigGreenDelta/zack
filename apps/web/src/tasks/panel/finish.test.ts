import { expect, it, vi } from "vitest";
import { finishTask, registerPanelFlush } from "./finish";

it.each([true, false])(
  "waits for the panel save (saved: %s)",
  async (saved) => {
    const pending = Promise.withResolvers<boolean>();
    const unregister = registerPanelFlush(12, () => pending.promise);
    const done = vi.fn();
    const finishing = finishTask(12, done);
    expect(done).not.toHaveBeenCalled();
    pending.resolve(saved);
    await finishing;
    expect(done).toHaveBeenCalledTimes(saved ? 1 : 0);
    unregister();
  },
);

it("does not flush another task or a closed panel", async () => {
  const flush = vi.fn(async () => false);
  const unregister = registerPanelFlush(12, flush);
  const done = vi.fn();
  await finishTask(13, done);
  unregister();
  await finishTask(12, done);
  expect(done).toHaveBeenCalledTimes(2);
  expect(flush).not.toHaveBeenCalled();
});
