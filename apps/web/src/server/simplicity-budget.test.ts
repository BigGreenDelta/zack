import { expect, it } from "vitest";
import { budgetFailures, measureDefaults } from "./simplicity-budget";

it("keeps the default workspace within its simplicity budget", async () => {
  const failures = budgetFailures(await measureDefaults());
  expect(failures, failures.join("\n\n")).toEqual([]);
});
