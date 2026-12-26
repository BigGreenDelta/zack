import { afterEach, expect, it, vi } from "vitest";
import { EditingRoom } from "./editing-room";

afterEach(() => {
  vi.useRealTimers();
});

it("distinguishes being here, typing, moving and leaving, across tabs", () => {
  vi.useFakeTimers();
  const room = new EditingRoom();
  const notify = vi.fn();
  const leave = room.join("one", "a", vi.fn());
  room.join("two", "a", vi.fn());
  room.join("three", "b", notify);
  expect(room.peers("b")).toEqual([]);
  const here = { anchor: { version: "1", index: 2 }, typing: 0 };
  room.update("one", 1, here);
  room.update("two", 1, here);
  expect(room.peers("a")).toEqual([]);
  expect(room.peers("b")).toEqual([{ ...here, id: "a" }]);
  room.update("one", 2, { ...here, typing: 4000 });
  vi.advanceTimersByTime(3000);
  expect(room.peers("b")[0].typing).toBe(1000);
  room.update("one", 3, { ...here, typing: 4000 });
  vi.advanceTimersByTime(3999);
  expect(room.peers("b")[0].typing).toBe(1);
  notify.mockClear();
  vi.advanceTimersByTime(1);
  expect(notify).toHaveBeenCalledOnce();
  expect(room.peers("b")[0].typing).toBe(0);
  room.update("two", 2, null);
  room.update("one", 5, { anchor: null, typing: 0 });
  room.update("one", 4, { ...here, typing: 4000 });
  expect(room.peers("b")).toEqual([{ anchor: null, id: "a", typing: 0 }]);
  vi.advanceTimersByTime(30_000);
  expect(room.peers("b")).toEqual([]);
  room.update("one", 6, here);
  leave();
  expect(room.peers("b")).toEqual([]);
});

it("drops the lock on disconnect, even if a late update arrives", () => {
  vi.useFakeTimers();
  const room = new EditingRoom();
  const leave = room.join("tab", "a", vi.fn());
  const typing = { anchor: null, typing: 4000 };
  room.update("tab", 1, typing);
  leave();
  room.update("tab", 2, typing);
  expect(room.empty).toBe(true);
  expect(room.peers("b")).toEqual([]);
});
