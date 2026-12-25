import { expect, it, vi } from "vitest";
import { claudeSafe } from "./harness.ts";
import { runConnected } from "./managed-runner.ts";
import { manageRunner } from "./runner-service.ts";

/**
 * A worker turns task text into commands with nobody watching. Only its
 * container limits what those can reach, so it starts nowhere else.
 */
it("starts and installs no worker outside its container", async () => {
  vi.stubEnv("ZACK_RUNNER_CONTAINER", undefined);
  try {
    await expect(manageRunner("install")).rejects.toThrow(/container/);
    await expect(
      runConnected(AbortSignal.timeout(3_000), true),
    ).rejects.toThrow(/container/);
  } finally {
    vi.unstubAllEnvs();
  }
});

it("lets Claude's file tools work in the task folder only", () => {
  const allowed = claudeSafe[claudeSafe.indexOf("--allowedTools") + 1];
  const rules = allowed.split(",");
  expect(rules).toContain("Read(./**)");
  expect(rules).toContain("Edit(./**)");
  for (const open of ["Read", "Edit", "Write", "Glob", "Grep"])
    expect(rules).not.toContain(open);
  // Its options can read and write files anywhere.
  expect(allowed).not.toContain("git diff");
});
