import { expect, it } from "vitest";
import { describeChanges, describeOp } from "../src/agent/labels.ts";

// Which language a label comes out in; the wording itself lives in the catalogue.
it("words an action label in the language it is asked for", () => {
  const input = { id: 12, status: "doing" };
  expect(describeOp("task.status", input, "de")).toBe("Z-12 → in Arbeit");
  expect(describeOp("task.status", input, "en")).toBe("Z-12 → in progress");
  expect(describeOp("task.list", { assignee: "robin" }, "de")).not.toBe(
    describeOp("task.list", { assignee: "robin" }, "en"),
  );
  // An operation without a label stays its name in both.
  expect(describeOp("unknown.op", {}, "en")).toBe("unknown.op");
  expect(describeOp("unknown.op", {}, "de")).toBe("unknown.op");
});

it("labels the values a click writes in the requested language", () => {
  const input = { id: 7, status: "review", assignee: null };
  const de = describeChanges("task.update", input, "de").detail.split("\n");
  const en = describeChanges("task.update", input, "en").detail.split("\n");
  expect(de).toHaveLength(3);
  expect(en).toHaveLength(3);
  expect(de[1]).toBe("Status: zur Freigabe");
  expect(en[1]).toBe("Status: awaiting approval");
  expect(de[2]).not.toBe(en[2]);
});
