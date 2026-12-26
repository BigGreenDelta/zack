import { afterEach, expect, it, vi } from "vitest";
import { autosave } from "./autosave";

afterEach(() => {
  vi.useRealTimers();
});

it("saves ten times in twenty seconds of uninterrupted typing", () => {
  vi.useFakeTimers();
  const clock = autosave();
  const save = vi.fn();
  for (let i = 1; i <= 200; i++) {
    clock.schedule(save);
    vi.advanceTimersByTime(100);
    expect(save).toHaveBeenCalledTimes(Math.floor(i / 20));
  }
  vi.runAllTimers();
  expect(save).toHaveBeenCalledTimes(10);
});

it("saves after the last key and cancels both timers on an explicit save", () => {
  vi.useFakeTimers();
  const clock = autosave();
  const save = vi.fn();
  clock.schedule(save);
  vi.advanceTimersByTime(600);
  clock.schedule(save);
  vi.advanceTimersByTime(699);
  expect(save).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  expect(save).toHaveBeenCalledOnce();
  clock.schedule(save);
  clock.cancel();
  vi.runAllTimers();
  expect(save).toHaveBeenCalledOnce();
});
