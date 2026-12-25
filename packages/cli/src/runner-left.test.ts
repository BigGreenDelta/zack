import { spawn } from "node:child_process";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, expect, it } from "vitest";

/** The real command line on a computer that an earlier version set up. */
const main = fileURLToPath(new URL("./main.ts", import.meta.url));
let home = "";
beforeEach(async () => {
  home = await mkdtemp(join(tmpdir(), "zack-runner-left-"));
});
afterEach(() => rm(home, { recursive: true, force: true }));

async function fixture(path: string, value: string) {
  await mkdir(dirname(join(home, path)), { recursive: true });
  await writeFile(join(home, path), value);
}

function zack(...args: string[]) {
  return new Promise<{ code: number | null; out: string }>((done) => {
    const child = spawn("bun", ["--no-env-file", main, ...args], {
      cwd: home,
      env: {
        PATH: process.env.PATH,
        HOME: home,
        XDG_CONFIG_HOME: join(home, ".config"),
        ZACK_KEYCHAIN: "off",
      },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let out = "";
    child.stdout.on("data", (chunk) => {
      out += chunk;
    });
    child.stderr.on("data", (chunk) => {
      out += chunk;
    });
    child.on("close", (code) => done({ code, out }));
  });
}

it("runs no job outside the worker container", async () => {
  // A valid job whose time is up: getting as far as reading it is the failure.
  const past = new Date(0).toISOString();
  await fixture(
    "job/job.json",
    JSON.stringify({ executor: "claude", leaseUntil: past, deadline: past }),
  );
  const { code, out } = await zack("__run-worker", join(home, "job"));
  expect(code, out).toBe(2);
  expect(out).toContain("only in its container");
}, 30_000);

it.each([
  [
    "receipt of a setup that stopped halfway",
    ".local/state/zack/runner/default/service.json",
    JSON.stringify({ installed: false, installedByConnect: true }),
  ],
  ...(process.platform === "linux"
    ? [
        [
          "unit without a receipt",
          ".config/systemd/user/zack-runner-default.service",
          "[Unit]\n",
        ],
      ]
    : []),
])(
  "ends a leftover service well, so nothing restarts it: %s",
  async (_, path, value) => {
    await fixture(path, value);
    const { code, out } = await zack("runner", "start");
    expect(code, out).toBe(0);
    expect(out).toContain("zack runner remove");
  },
  30_000,
);
