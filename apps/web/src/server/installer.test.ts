import { spawnSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { installer } from "./cli.server";

let root = "";
beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), "zack-installer-"));
  await writeFile(
    join(root, "manifest.json"),
    JSON.stringify({
      version: "1.0.0+git.abcdef0",
      sha256: "a".repeat(64),
      bundle: "/cli/zack-1.0.0+git.abcdef0.mjs",
      tarball: "/cli/zack-1.0.0+git.abcdef0.tgz",
    }),
  );
  vi.stubEnv("ZACK_CLI_DIST", root);
});
afterAll(async () => {
  vi.unstubAllEnvs();
  await rm(root, { recursive: true, force: true });
});

it("never replaces a CLI installed from another server", async () => {
  const home = join(root, "home");
  await mkdir(join(home, ".local", "bin"), { recursive: true });
  await mkdir(join(home, ".config", "zack"), { recursive: true });
  const installed = join(home, ".local", "bin", "zack");
  await writeFile(installed, "the CLI from the first server", { mode: 0o755 });
  await writeFile(
    join(home, ".config", "zack", "origin"),
    "https://first.example.test\n",
  );
  const script = await installer("https://second.example.test", "sh").text();
  const run = spawnSync("sh", ["-c", script], {
    encoding: "utf8",
    env: { PATH: process.env.PATH, HOME: home },
  });
  expect(run.status, run.stderr).toBe(0);
  expect(run.stdout).toContain("stays as installed from https://first");
  expect(run.stdout).toContain("To switch on purpose");
  expect(await readFile(installed, "utf8")).toBe(
    "the CLI from the first server",
  );
});
