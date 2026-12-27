import { expect, it } from "vitest";
import type { TaskField } from "../fields/data";
import { type Project, showsSides, type TaskCard } from "../tasks/model";
import { choiceSections } from "./choice-sections";

const field: TaskField = {
  id: "first",
  project: "orchard",
  name: "Epic",
  kind: "choice",
  choices: ["Launch", "Design", "Winter"],
  archivedAt: null,
};
const child = {
  ...field,
  id: "child",
  project: "pears",
  name: "epic",
  choices: ["design", "Old"],
};
const task = (
  num: number,
  project: string,
  customFields?: TaskCard["customFields"],
) => ({ num, project, customFields }) as TaskCard;

it("keeps empty choices, filtered progress, child values and task sort order", () => {
  const cards = [
    task(4, "pears", { epic: "design" }),
    task(2, "orchard", { Epic: "Design" }),
    task(3, "other", { Epic: "Design" }),
    task(1, "orchard"),
    task(5, "pears", { epic: "Old" }),
  ];
  const other = {
    ...field,
    project: "other",
    kind: "text" as const,
    choices: null,
  };
  const { rows, accepts, current } = choiceSections(
    field,
    [field, child, other],
    cards,
    [
      { choice: "Launch", done: 3, total: 12 },
      { choice: "Old", done: 0, total: 1 },
      { choice: "Past", done: 3, total: 3 },
      { choice: "Later", done: 0, total: 1 },
      { choice: "Design", done: 2, total: 3 },
      { choice: "design", done: 0, total: 1 },
    ],
  );
  expect(
    rows.map((row) => [row.value, row.tasks.map((task) => task.num)]),
  ).toEqual([
    ["Launch", []],
    ["Design", [4, 2]],
    ["Winter", []],
    ["Old", [5]],
    ["Later", []],
    [null, [3, 1]],
  ]);
  expect(rows[0]).toMatchObject({ done: 3, total: 12 });
  expect(rows[1]).toMatchObject({ done: 2, total: 4 });
  expect(current(cards[0])).toBe(rows[1]);
  expect(accepts(cards[0], rows[0])).toBe(false);
  expect(accepts(cards[0], rows[5])).toBe(true);
  expect(accepts(cards[1], rows[3])).toBe(false);
  expect(accepts(cards[2], rows[1])).toBe(false);
  expect(accepts(cards[4], rows[1])).toBe(true);
});

it("only ungrouped products using Sales keep columns and focus controls", () => {
  const plain = {
    tier: "produkt",
    open: { sales: 0 },
    focus: "sales",
  } as Project;
  expect(showsSides(plain)).toBe(false);
  expect(showsSides({ ...plain, hasSales: true })).toBe(true);
  expect(showsSides({ ...plain, hasSales: true, tier: "firma" })).toBe(false);
  expect(
    showsSides({
      ...plain,
      hasSales: true,
      grouping: { fieldId: field.id, progress: [] },
    }),
  ).toBe(false);
});
