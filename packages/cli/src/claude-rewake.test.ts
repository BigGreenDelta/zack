import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";

// Claude Code's print mode waits for this hook before it ends.
it("does not keep a scripted Claude run open", async () => {
  const home = await mkdtemp(
    join(process.env.ZACK_TEST_HOME ?? tmpdir(), "rewake-"),
  );
  const child = spawn(
    "bun",
    [
      fileURLToPath(new URL("./main.ts", import.meta.url)),
      "__zack-idle-claude",
    ],
    {
      env: {
        PATH: process.env.PATH,
        HOME: home,
        CLAUDE_CODE_ENTRYPOINT: "sdk-cli",
      },
      stdio: ["pipe", "ignore", "ignore"],
    },
  );
  try {
    child.stdin.end(JSON.stringify({ session_id: "scripted" }));
    const code = await new Promise((resolve) => {
      child.once("exit", resolve);
      setTimeout(() => resolve("still open"), 15_000).unref();
    });
    expect(code).toBe(0);
  } finally {
    child.kill("SIGKILL");
    await rm(home, { recursive: true, force: true });
  }
});
