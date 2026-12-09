import { describe, expect, it, vi } from "vitest";
import { watchDragEscape } from "./useDragEscape";

type Fake = {
  type: string;
  key?: string;
  pointerId?: number;
  target?: unknown;
  defaultPrevented: boolean;
  stopped: boolean;
  preventDefault(): void;
  stopImmediatePropagation(): void;
};
/**
 * No DOM here, and Node's EventTarget does not remove capture listeners the
 * way browsers do: a small window stand-in that does.
 */
class View {
  private listeners: { type: string; fn: (event: Fake) => void }[] = [];
  addEventListener(type: string, fn: (event: Fake) => void) {
    this.listeners.push({ type, fn });
  }
  removeEventListener(type: string, fn: (event: Fake) => void) {
    this.listeners = this.listeners.filter(
      (entry) => entry.type !== type || entry.fn !== fn,
    );
  }
  count() {
    return this.listeners.length;
  }
  dispatchEvent(event: Fake) {
    for (const entry of [...this.listeners]) {
      if (entry.type !== event.type || !this.listeners.includes(entry))
        continue;
      entry.fn(event);
      if (event.stopped) break;
    }
  }
}
const fake = (type: string, extra: Partial<Fake> = {}): Fake => ({
  type,
  defaultPrevented: false,
  stopped: false,
  preventDefault() {
    this.defaultPrevented = true;
  },
  stopImmediatePropagation() {
    this.stopped = true;
  },
  ...extra,
});

function setup() {
  const view = new View();
  const captured = new Set([7]);
  const target = {
    hasPointerCapture: (id: number) => captured.has(id),
    releasePointerCapture: vi.fn((id: number) => captured.delete(id)),
  };
  const cancel = vi.fn();
  const stop = watchDragEscape(
    view as unknown as EventTarget,
    target,
    7,
    cancel,
  );
  return { view, target, cancel, stop };
}
const key = (name: string) => fake("keydown", { key: name });
const pointer = (type: string, pointerId = 7) => fake(type, { pointerId });
const click = () => fake("click");

describe("watchDragEscape", () => {
  it("cancels a running drag on Escape and releases the pointer", () => {
    const { view, target, cancel } = setup();
    const other = vi.fn();
    view.addEventListener("keydown", other);
    const event = key("Escape");
    view.dispatchEvent(event);
    expect(cancel).toHaveBeenCalledOnce();
    expect(target.releasePointerCapture).toHaveBeenCalledWith(7);
    // Escape does nothing else while it cancels a drag (no panel closes).
    expect(event.defaultPrevented).toBe(true);
    expect(other).not.toHaveBeenCalled();
  });

  it("keeps the release after Escape from clicking what lies under it", async () => {
    const { view } = setup();
    view.dispatchEvent(key("Escape"));
    view.dispatchEvent(pointer("pointerup"));
    const swallowed = click();
    view.dispatchEvent(swallowed);
    expect(swallowed.defaultPrevented).toBe(true);
    // Only that one click: the next one is a new gesture.
    await new Promise((resolve) => setTimeout(resolve, 0));
    const next = click();
    view.dispatchEvent(next);
    expect(next.defaultPrevented).toBe(false);
  });

  it("ignores other keys and stops listening once the pointer is released", () => {
    const { view, cancel } = setup();
    view.dispatchEvent(key("Enter"));
    view.dispatchEvent(pointer("pointerup", 9));
    view.dispatchEvent(pointer("pointerup"));
    view.dispatchEvent(key("Escape"));
    expect(cancel).not.toHaveBeenCalled();
    const after = click();
    view.dispatchEvent(after);
    expect(after.defaultPrevented).toBe(false);
  });

  it("cancels only once and can be stopped by its owner", () => {
    const first = setup();
    first.view.dispatchEvent(key("Escape"));
    first.view.dispatchEvent(key("Escape"));
    expect(first.cancel).toHaveBeenCalledOnce();

    const second = setup();
    second.stop();
    second.view.dispatchEvent(key("Escape"));
    expect(second.cancel).not.toHaveBeenCalled();
  });

  it("lets a click before the release through, such as one from the keyboard", () => {
    const { view } = setup();
    view.dispatchEvent(key("Escape"));
    const keyboard = click();
    view.dispatchEvent(keyboard);
    expect(keyboard.defaultPrevented).toBe(false);
  });

  it("leaves nothing behind when the window loses focus before the release", () => {
    const { view, cancel } = setup();
    view.dispatchEvent(key("Escape"));
    view.dispatchEvent(fake("blur", { target: {} })); // a field's blur
    expect(view.count()).toBeGreaterThan(0);
    view.dispatchEvent(fake("blur", { target: view }));
    expect(view.count()).toBe(0);
    view.dispatchEvent(pointer("pointerup"));
    const later = click();
    view.dispatchEvent(later);
    expect(later.defaultPrevented).toBe(false);
    expect(cancel).toHaveBeenCalledOnce();
  });

  it("leaves nothing behind when its owner stops it after a cancel", () => {
    const { view, stop } = setup();
    view.dispatchEvent(key("Escape"));
    stop();
    expect(view.count()).toBe(0);
  });

  it("leaves nothing behind on pointer cancel", () => {
    const { view } = setup();
    view.dispatchEvent(key("Escape"));
    view.dispatchEvent(pointer("pointercancel"));
    expect(view.count()).toBe(0);
  });
});
