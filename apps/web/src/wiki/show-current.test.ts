import { expect, it, vi } from "vitest";
import { selectAddress } from "./editor/Chrome";
import { leaveSearch, rowFinder } from "./show-current";

// A tree of 1,400 rows, 31 pixels each, with 600 pixels in view.
const view = (scrollTop: number) => ({
  top: 100,
  bottom: 700,
  scrollTop,
  end: 1400 * 31 - 600,
});
const row = (index: number, scrollTop: number) => {
  const top = 100 + index * 31 - scrollTop;
  return { top, bottom: top + 30 };
};
const look = (
  finder: ReturnType<typeof rowFinder>,
  index: number,
  scrollTop = 0,
  dragging = false,
) => finder.found(row(index, scrollTop), view(scrollTop), dragging);

it("puts the row of an opened page in the middle, once", () => {
  const finder = rowFinder();
  finder.opened("page-1000", 5000);
  expect(finder.wanted()).toBe("page-1000");
  expect(look(finder, 1000)).toBe(1000 * 31 + 15 - 300);
  expect(finder.wanted()).toBeUndefined();
  finder.opened("page-1399", 6000);
  expect(look(finder, 1399)).toBe(1400 * 31 - 600);
  finder.opened("page-0", 7000);
  expect(look(finder, 0, 20_000)).toBe(0);
});

it("leaves the tree alone when the row is in view", () => {
  const finder = rowFinder();
  finder.opened("page-10", 5000);
  expect(look(finder, 10)).toBeUndefined();
  // Half hidden is not in view, unless it was clicked there.
  finder.opened("page-10", 6000);
  expect(look(finder, 10, 325)).toBeDefined();
  finder.clicked("page-11");
  finder.opened("page-11", 7000);
  expect(finder.wanted()).toBeUndefined();
  finder.opened("page-12", 8000);
  expect(finder.wanted()).toBe("page-12");
});

it("leaves the tree alone while a person scrolls or drags in it", () => {
  const finder = rowFinder();
  // Still rolling as the page opens, and scrolled before its row came.
  for (const at of [4800, 9000]) {
    finder.scrolled(at, at);
    finder.opened("page-1000", at === 4800 ? 5000 : 8900);
    expect(look(finder, 1000)).toBeUndefined();
  }
  finder.opened("page-1000", 20_000);
  expect(look(finder, 1000, 0, true)).toBeUndefined();
  // Its own move does not count as a person's.
  finder.opened("page-1000", 30_000);
  const top = look(finder, 1000) ?? 0;
  finder.scrolled(top, 30_010);
  finder.opened("page-200", 30_100);
  expect(look(finder, 200, top)).toBe(200 * 31 + 15 - 300);
});

it("looks once more after the router has put the tree back", () => {
  const finder = rowFinder();
  finder.opened("page-1000", 5000);
  const top = look(finder, 1000, 400);
  finder.putBack(400, 5002);
  finder.scrolled(400, 5010);
  expect(finder.wanted()).toBe("page-1000");
  expect(look(finder, 1000, 400)).toBe(top);
  // Only then: opening a window over the page later changes nothing.
  finder.putBack(400, 5500);
  expect(finder.wanted()).toBeUndefined();
  finder.opened("page-3", 9000);
  look(finder, 3);
  finder.putBack(0, 60_000);
  expect(finder.wanted()).toBeUndefined();
  // A row clicked in the tree is not looked for at all.
  finder.clicked("page-4");
  finder.opened("page-4", 70_000);
  finder.putBack(0, 70_010);
  expect(finder.wanted()).toBeUndefined();
});

it("goes from the search to the first page, or to the first result", () => {
  const press = (
    key: string,
    result: { click: () => void; focus: () => void } | null,
    toFirstPage?: () => void,
  ) => {
    const preventDefault = vi.fn();
    leaveSearch({ key, preventDefault }, result, toFirstPage);
    return preventDefault.mock.calls.length > 0;
  };
  const first = vi.fn();
  expect(press("ArrowDown", null, first)).toBe(true);
  expect(press("a", null, first)).toBe(false);
  expect(first).toHaveBeenCalledTimes(1);
  const result = { click: vi.fn(), focus: vi.fn() };
  press("ArrowDown", result);
  expect(result.focus).toHaveBeenCalledTimes(1);
  press("Enter", result);
  expect(result.click).toHaveBeenCalledTimes(1);
  expect(press("ArrowDown", null)).toBe(false);
});

it("selects the address of a link that is shown a moment later", () => {
  const field = {
    value: "",
    selected: "",
    select() {
      this.selected = this.value;
    },
  };
  selectAddress(field, "/wiki/harbour");
  expect(field.selected).toBe("/wiki/harbour");
});
