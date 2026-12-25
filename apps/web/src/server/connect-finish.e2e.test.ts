import { spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync } from "node:fs";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { expect, it } from "vitest";
import { finishLimit } from "../../../../packages/cli/src/connect-command.ts";
import {
  decide,
  finish,
  home,
  origin,
  profileData,
  profilePath,
  resultBody,
  resume,
  startApproval,
  state,
  waitForCode,
  zack,
} from "./connect-testing";

// Finishing a saved approval: what is kept when setup races, stalls or dies.

it("does not restore an older profile when connection setup finishes last", async () => {
  const name = "setup-race";
  const code = await startApproval(name, "--begin", "--start", "next");
  expect((await decide(code)).ok).toBe(true);
  // A later approval commits a different workspace while A is finishing prime.
  const path = profilePath(name);
  const newer = {
    url: "https://other.example.test",
    name: "Wave",
    oauth: { clientId: "newer", store: "file" },
  };
  state.onPrime = async () => {
    await writeFile(path, JSON.stringify(newer));
  };
  try {
    expect((await waitForCode(name, code)).code).toBe(0);
    expect(await profileData(name)).toEqual(newer);
  } finally {
    state.onPrime = undefined;
  }
}, 180_000);

it("preserves an outstanding approval when refreshing an earlier connection", async () => {
  const name = "pending-refresh";
  const first = await startApproval(name);
  expect((await decide(first)).ok).toBe(true);
  expect((await waitForCode(name, first)).code).toBe(0);
  const next = await startApproval(name, "--new");
  const saved = await profileData(name);
  saved.oauth.tokens.expiresAt = Date.now();
  await writeFile(profilePath(name), JSON.stringify(saved));
  expect((await zack(["--profile", name, "me", "--json"])).code).toBe(0);
  expect((await profileData(name)).pending?.userCode).toBe(next);
  expect((await decide(next)).ok).toBe(true);
  expect((await waitForCode(name, next)).code).toBe(0);
}, 180_000);

it("keeps the wait setting and returns before connection setup after approval", async () => {
  const name = "bounded-setup";
  const code = await startApproval(name);
  const pending = await resume(name, code);
  expect(JSON.parse(pending.out).next[0]).toContain("--wait 0");
  expect((await decide(code)).ok).toBe(true);
  let prime = false;
  state.onPrime = async () => {
    prime = true;
  };
  try {
    const result = await resume(name, code, "20");
    expect(result.code, result.out).toBe(10);
    expect(resultBody(result.out).next[0]).toContain(`--finish ${code}`);
    expect(prime).toBe(false);
    expect((await resume(name, code)).code).toBe(10);
    expect((await finish(name, code)).code).toBe(0);
    expect(prime).toBe(true);
  } finally {
    state.onPrime = undefined;
  }
}, 180_000);

it("requests a fresh link when the approved token response is lost in transit", async () => {
  const name = "lost-token";
  const code = await startApproval(name);
  expect((await decide(code)).ok).toBe(true);
  state.lostToken = true;
  try {
    const result = await resume(name, code);
    expect(result.code, result.out).toBe(2);
    expect(JSON.parse(result.out)).toMatchObject({
      data: { state: "interrupted" },
      next: [],
    });
    expect(result.out).toContain("fresh approval link");
  } finally {
    state.lostToken = false;
  }
}, 180_000);

it("works on with the next command when the answer to a refresh is lost in transit", async () => {
  const name = "lost-refresh";
  const code = await startApproval(name);
  expect((await decide(code)).ok).toBe(true);
  const approved = await resume(name, code);
  expect(resultBody(approved.out).data.state, approved.out).toBe("approved");
  const path = join(home, `.config/zack/profile-${name}.json`);
  const saved = JSON.parse(await readFile(path, "utf8"));
  const spent = saved.oauth.tokens.refreshToken;
  saved.oauth.tokens.expiresAt = 0;
  await writeFile(path, JSON.stringify(saved));
  state.lostToken = true;
  try {
    const lost = await zack(["--profile", name, "me", "--json"]);
    expect(lost.code, lost.out).toBe(6);
  } finally {
    state.lostToken = false;
  }
  const next = await zack(["--profile", name, "me", "--json"]);
  expect(next.code, next.out).toBe(0);
  const after = JSON.parse(await readFile(path, "utf8")).oauth;
  expect(after.lostAt).toBeUndefined();
  expect(after.tokens.refreshToken).not.toBe(spent);
}, 180_000);

it("finishes a saved approval even after a replacement link has been printed", async () => {
  const name = "saved-finish";
  const first = await startApproval(name, "--begin", "--can", "First approval");
  expect((await decide(first)).ok).toBe(true);
  expect(resultBody((await resume(name, first)).out).data.state).toBe(
    "approved",
  );
  const next = await startApproval(name, "--new", "--can", "Second approval");
  expect((await profileData(name)).approvedCode).toBe(first);
  const original = await finish(name, first);
  expect(original.code, original.out).toBe(0);
  expect(resultBody(original.out).data.capabilities).toContain(
    "First approval",
  );
  expect(resultBody(original.out).data.capabilities).not.toContain(
    "Second approval",
  );
  expect((await decide(next)).ok).toBe(true);
  expect((await resume(name, next)).code).toBe(10);
  expect((await finish(name, first)).code).toBe(2);
  const replacement = await finish(name, next);
  expect(replacement.code, replacement.out).toBe(0);
  expect(resultBody(replacement.out).data.capabilities).toContain(
    "Second approval",
  );
}, 180_000);

it("refuses a superseded finish before writing the harness ledger", async () => {
  const name = "superseded-finish";
  const code = await startApproval(name);
  expect((await decide(code)).ok).toBe(true);
  expect((await resume(name, code)).code).toBe(10);
  const ledger = join(home, ".config", "zack", "connect-install.json");
  const snapshot = () => (existsSync(ledger) ? readFile(ledger, "utf8") : null);
  const before = await snapshot();
  state.beforeRoute = async (path) => {
    if (path !== "/api/v1/op/actor.list") return;
    await writeFile(
      profilePath(name),
      JSON.stringify({
        url: "https://other.example.test",
        oauth: { clientId: "replacement", store: "file" },
      }),
    );
  };
  try {
    const result = await finish(name, code, { CLAUDECODE: "1" });
    expect(result.code, result.out).toBe(2);
    expect(resultBody(result.out).data.state).toBe("superseded");
    expect(await snapshot()).toBe(before);
  } finally {
    state.beforeRoute = undefined;
  }
}, 180_000);

it("recovers a connect-install lock after its owner is killed", async () => {
  const name = "dead-lock";
  const code = await startApproval(name);
  expect((await decide(code)).ok).toBe(true);
  expect((await resume(name, code)).code).toBe(10);
  const ledger = resolve(
    __dirname,
    "../../../../packages/cli/src/connect-ledger.ts",
  );
  const owner = spawn(
    "bun",
    [
      "--no-env-file",
      "-e",
      `import { withConnectLock } from ${JSON.stringify(ledger)}; await withConnectLock(async () => { console.log("locked"); await Bun.sleep(120_000); })`,
    ],
    {
      cwd: home,
      env: {
        PATH: process.env.PATH,
        HOME: home,
        XDG_CONFIG_HOME: join(home, ".config"),
      },
      stdio: ["ignore", "pipe", "ignore"],
    },
  );
  const exited = once(owner, "exit");
  try {
    const [message] = await Promise.race([
      once(owner.stdout, "data"),
      exited.then(() => {
        throw new Error("Lock owner did not start.");
      }),
    ]);
    expect(String(message).trim()).toBe("locked");
  } finally {
    owner.kill("SIGKILL");
    await exited;
  }
  const result = await finish(name, code);
  expect(result.code, result.out).toBe(0);
}, 180_000);

it("prints the same finish command when the shared setup budget runs out", async () => {
  // What is left for start and exit before a shell gives up after 30 seconds.
  expect(finishLimit).toBeLessThanOrEqual(24_000);
  const name = "finish-budget";
  const code = await startApproval(name);
  expect((await decide(code)).ok).toBe(true);
  await resume(name, code);
  let validatingAt = 0;
  state.beforeRoute = async (path) => {
    if (path === "/api/v1/op/me") validatingAt ||= Date.now();
    if (path === "/api/v1/op/me" || path === "/cli/manifest.json")
      await new Promise((resolve) => setTimeout(resolve, 5_000));
  };
  try {
    // Two slow answers of five seconds each do not fit into eight.
    const deferred = await finish(name, code, {
      ZACK_FINISH_TIMEOUT_MS: "8000",
    });
    expect(deferred.code, deferred.out).toBe(10);
    expect(validatingAt).toBeGreaterThan(0);
    expect(Date.now() - validatingAt).toBeLessThan(
      30_000 - finishLimit + 8_000,
    );
    expect(resultBody(deferred.out).next).toEqual([
      `zack --profile ${name} connect --url "${origin}" --finish ${code}`,
    ]);
  } finally {
    state.beforeRoute = undefined;
  }
  expect((await finish(name, code)).code).toBe(0);
}, 180_000);

it("names a worker service that an earlier version left on this computer", async () => {
  const name = "worker-left";
  const code = await startApproval(name);
  expect((await decide(code)).ok).toBe(true);
  expect((await resume(name, code)).code).toBe(10);
  const receipt = join(home, ".local/state/zack/runner", name, "service.json");
  await mkdir(dirname(receipt), { recursive: true });
  await writeFile(receipt, JSON.stringify({ installed: true }));
  const result = await finish(name, code);
  expect(result.code, result.out).toBe(0);
  const { runner } = resultBody(result.out).data;
  expect(runner.state).toBe("installed");
  expect(runner.detail).toContain(`zack --profile ${name} runner remove`);
  expect(runner.detail).not.toContain("No background worker runs");
}, 180_000);
