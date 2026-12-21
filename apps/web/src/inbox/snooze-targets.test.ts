import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import ts from "typescript";
import { expect, it, vi } from "vitest";

// Exercise the card's actual write and undo callbacks without mounting the
// stack, which also subscribes to keyboard, push and query services.
const stack = readFileSync(new URL("./Stack.tsx", import.meta.url), "utf8");
const source = stack.slice(
  stack.indexOf("const snooze = ("),
  stack.indexOf("const takeNote = ("),
);
const script = ts.transpile(source, { target: ts.ScriptTarget.ESNext });

it.each(
  [
    [{ id: "a", taskId: "one" }],
    [
      { id: "a", taskId: "one" },
      { id: "b", taskId: "one" },
    ],
    [
      { id: "a", taskId: "one" },
      { id: "b", taskId: "two" },
      { id: "c", taskId: "two" },
    ],
  ].map((items) => ({ items })),
)("snoozes and wakes $items with one request each", async ({ items }) => {
  const op = vi.fn(async () => ({}));
  const until = new Date("2026-12-22T00:00:00Z");
  const decide = vi.fn();
  runInNewContext(`${script}\nsnooze(until)`, {
    op,
    until,
    decide,
    snoozable: () => true,
    snoozeKey: { current: "card" },
    queueRef: { current: [{ key: "card", items }] },
  });
  const [, , apply, , undo] = decide.mock.calls[0];
  await apply();
  await undo();
  const target = {
    id: "a",
    ...(items.length > 1 ? { ids: items.slice(1).map((row) => row.id) } : {}),
  };
  expect(op.mock.calls).toEqual([
    ["inbox.clear", { ...target, snoozeUntil: until.toISOString() }],
    ["inbox.clear", { ...target, snoozeUntil: null }],
  ]);
});
