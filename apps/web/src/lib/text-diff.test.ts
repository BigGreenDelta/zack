import { expect, test } from "vitest";
import { type DiffRow, textDiff } from "./text-diff";

const show = (rows: DiffRow[]) =>
  rows.map((row) =>
    row.type === "gap"
      ? `(${row.lines})`
      : { same: "  ", removed: "- ", added: "+ " }[row.type] +
        row.parts
          .map((part) => (part.changed ? `[${part.text}]` : part.text))
          .join(""),
  );
const numbered = (count: number) =>
  Array.from({ length: count }, (_, index) => `line ${index + 1}`);

test("shows a changed line whole, its words marked, with two lines around it", () => {
  const before = numbered(12);
  const after = [...before];
  before[5] = "The studio opens at nine in the morning.";
  after[5] = "The studio opens at ten in the morning.";
  expect(show(textDiff(before.join("\n"), after.join("\n")))).toEqual([
    "(3)",
    "  line 4",
    "  line 5",
    "- The studio opens at [nine] in the morning.",
    "+ The studio opens at [ten] in the morning.",
    "  line 7",
    "  line 8",
    "(4)",
  ]);
});

test("shows added, removed and unrelated lines without word marks", () => {
  expect(show(textDiff("", "One\nTwo"))).toEqual(["+ One", "+ Two"]);
  expect(show(textDiff("One\nTwo", ""))).toEqual(["- One", "- Two"]);
  expect(show(textDiff("a\nb\nc", "a\nc"))).toEqual(["  a", "- b", "  c"]);
  expect(show(textDiff("Red paint", "Seven quick foxes jump"))).toEqual([
    "- Red paint",
    "+ Seven quick foxes jump",
  ]);
});

test("every line of the old and the new text can be read back", () => {
  const before = "a\nb\n\nc\nd";
  const after = "b\nx\n\nd\ne";
  const side = (skip: string) =>
    textDiff(before, after)
      .flatMap((row) =>
        row.type === "gap" || row.type === skip
          ? []
          : [row.parts.map((part) => part.text).join("")],
      )
      .join("\n");
  expect(side("added")).toBe(before);
  expect(side("removed")).toBe(after);
});

test("a very long rewrite is shown as replaced instead of freezing the page", () => {
  const before = numbered(3_000).map((line) => `old ${line}`);
  const after = numbered(3_000).map((line) => `new ${line}`);
  const rows = textDiff(before.join("\n"), after.join("\n"));
  expect(rows).toHaveLength(6_000);
  expect(rows[0].type).toBe("removed");
});
