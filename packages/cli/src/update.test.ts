import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import {
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  realpath,
  rm,
  writeFile,
} from "node:fs/promises";
import { createServer, type Server } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { manifest } from "@zack/core";
import { afterAll, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { embeddedVersion } from "./embedded.ts";

/**
 * The CLI replaces itself only when a person runs `zack update` and agrees.
 * Runs the real command line from an installer-owned file, against a server
 * that offers another version.
 */
const offered = "9.9.9+git.abcdef00";
const replacement = `#!/usr/bin/env node\nconsole.log("replaced");\n`;
let root = "";
let installed = "";
let origin = "";
let server: Server;
let asked: string[] = [];

beforeAll(async () => {
  root = await realpath(await mkdtemp(join(tmpdir(), "zack-update-")));
  server = createServer((request, response) => {
    const path = request.url ?? "";
    asked.push(path);
    response.setHeader("content-type", "application/json");
    response.setHeader("x-zack-version", offered);
    if (path === "/cli/manifest.json")
      return response.end(
        JSON.stringify({
          version: offered,
          sha256: createHash("sha256").update(replacement).digest("hex"),
          bundle: `/cli/zack-${offered}.mjs`,
        }),
      );
    if (path.startsWith("/cli/zack-")) return response.end(replacement);
    response.end(
      JSON.stringify({
        ok: true,
        data:
          path === "/api/v1/ops"
            ? manifest.filter(({ name }) => name === "me")
            : { handle: "codex-toni", name: "Codex", kind: "agent" },
      }),
    );
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("no port");
  origin = `http://127.0.0.1:${address.port}`;
  installed = join(root, ".local/bin/zack");
});
beforeEach(async () => {
  asked = [];
  await rm(join(root, ".config"), { recursive: true, force: true });
  await mkdir(join(root, ".config/zack"), { recursive: true });
  await mkdir(join(root, ".local/bin"), { recursive: true });
  await writeFile(join(root, ".config/zack/origin"), `${origin}\n`);
  const main = fileURLToPath(new URL("./main.ts", import.meta.url));
  await writeFile(installed, `import ${JSON.stringify(main)};\n`);
});
afterAll(async () => {
  server?.closeAllConnections();
  server?.close();
  await rm(root, { recursive: true, force: true });
});

async function zack(...args: string[]) {
  const child = spawn("bun", ["--no-env-file", installed, ...args], {
    cwd: root,
    env: {
      PATH: process.env.PATH,
      HOME: root,
      XDG_CONFIG_HOME: join(root, ".config"),
      ZACK_KEYCHAIN: "off",
      ZACK_URL: origin,
      ZACK_TOKEN: "zk_update-fixture",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let out = "";
  let err = "";
  child.stdout.on("data", (chunk) => {
    out += chunk;
  });
  child.stderr.on("data", (chunk) => {
    err += chunk;
  });
  const code = await new Promise((done) => child.on("close", done));
  return { code, out, err };
}

it("works on with another server version and only says how to update", async () => {
  const before = await readFile(installed, "utf8");
  const first = await zack("me");
  expect(first.code, first.err).toBe(0);
  expect(first.out).toContain("codex-toni");
  expect(first.err).toContain(offered);
  expect(first.err).toContain("zack update");
  // Long enough for a detached process to fetch and place another release.
  await new Promise((done) => setTimeout(done, 3000));
  expect(await readFile(installed, "utf8")).toBe(before);
  expect(asked.filter((path) => path.startsWith("/cli/"))).toEqual([]);
  // Said once a day, not with every command.
  expect((await zack("me")).err).not.toContain("zack update");
}, 30_000);

it("shows both versions first and changes nothing without a yes", async () => {
  const before = await readFile(installed, "utf8");
  const shown = await zack("update");
  expect(shown.out).toContain(embeddedVersion);
  expect(shown.out).toContain(offered);
  // An agent reads this output: it names the person's command, no way around them.
  expect(shown.out).toContain("A person can run `zack update`");
  expect(shown.out).not.toContain("--yes");
  expect(await readFile(installed, "utf8")).toBe(before);
  expect(asked).not.toContain(`/cli/zack-${offered}.mjs`);
}, 30_000);

it("updates after a yes, with both versions printed before the change", async () => {
  const done = await zack("update", "--yes");
  expect(done.err).toMatch(
    new RegExp(
      `Installed: ${RegExp.escape(embeddedVersion)}[\\s\\S]*Offered by ${RegExp.escape(origin)}: ${RegExp.escape(offered)}`,
    ),
  );
  expect(await readFile(installed, "utf8")).toBe(replacement);
  expect(await readdir(join(root, ".local/bin"))).not.toContainEqual(
    expect.stringMatching(/\.tmp$/),
  );
}, 30_000);

it("keeps the worker's own updates off unless its configuration asks", async () => {
  vi.stubEnv("ZACK_RUNNER_IMMUTABLE", "");
  const config = join(root, "runner.json");
  vi.stubEnv("ZACK_RUNNER_CONFIG", config);
  try {
    const { runnerConfig } = await import("./worker-config.ts");
    await writeFile(config, "{}");
    expect((await runnerConfig()).autoUpdate).toBe(false);
    await writeFile(config, JSON.stringify({ autoUpdate: true }));
    expect((await runnerConfig()).autoUpdate).toBe(true);
  } finally {
    vi.unstubAllEnvs();
  }
});
