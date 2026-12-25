import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { landFocus } from "./land-focus";

/** Just enough of a page: who has the focus, and what lies in what. */
class Item {
  constructor(readonly inside: Item[] = []) {}
  contains(other: Item): boolean {
    return other === this || this.inside.some((item) => item.contains(other));
  }
  focus() {
    page.activeElement = this;
  }
}
const heading = new Item();
const frame = new Item([heading]);
const field = new Item();
const body = new Item([frame, field]);
const page = { body, activeElement: body };
let frames: (() => void)[];

beforeEach(() => {
  vi.useFakeTimers();
  frames = [];
  page.activeElement = body;
  vi.stubGlobal("document", page);
  vi.stubGlobal("requestAnimationFrame", (run: () => void) => frames.push(run));
  vi.stubGlobal("cancelAnimationFrame", (id: number) => {
    if (id) frames[id - 1] = () => {};
  });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
const land = (done = () => {}) =>
  landFocus(() => heading as unknown as HTMLElement, done);
const draw = () => {
  for (const run of frames.splice(0)) run();
};

it("comes after the window took the focus back, however late its frame is", () => {
  // The window asked for its frame when the button went away.
  requestAnimationFrame(() => frame.focus());
  const done = vi.fn();
  land(done);
  vi.advanceTimersByTime(400);
  expect(page.activeElement).toBe(body);
  draw();
  expect(page.activeElement).toBe(heading);
  expect(done).toHaveBeenCalledOnce();
});

it("leaves the focus with somebody who types elsewhere by then", () => {
  land();
  vi.advanceTimersByTime(100);
  field.focus();
  draw();
  expect(page.activeElement).toBe(field);
});

it("does nothing once it is taken back", () => {
  const stop = land();
  vi.advanceTimersByTime(100);
  stop();
  draw();
  expect(page.activeElement).toBe(body);
});
