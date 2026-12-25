import { existsSync } from "node:fs";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { callOp } from "@zack/core";
import { eq } from "drizzle-orm";
import { expect, it, vi } from "vitest";
import {
  cookie,
  copyPrompt,
  type Db,
  database,
  decide,
  finish,
  home,
  humanSteps,
  origin,
  playbookCommand,
  resultBody,
  resume,
  startApproval,
  state,
  waitForCode,
  zack,
} from "./connect-testing";

// Pairing and browser approval: from the pasted prompt to a saved sign-in.

it("connects from one pasted prompt with zero steps for the person", async () => {
  const copied = await copyPrompt();
  expect(copied.prompt).toContain(`${origin}/a/pair`);
  expect(copied.prompt).toContain(copied.code);
  const args = await playbookCommand(`${origin}/a/pair`);

  await mkdir(join(home, ".claude/CLAUDE.md"), { recursive: true });
  await mkdir(join(home, ".cursor"), { recursive: true });
  const ledger = join(home, ".config/zack/connect-install.json");
  state.beforeRoute = async (path, req) => {
    if (
      path.endsWith("/connection.update") &&
      (await req.clone().json()).wakeCheck
    )
      throw Error("Offline fixture");
  };
  const first = await zack(["connect", ...args], {
    ZACK_PAIRING_CODE: copied.code,
  }).finally(() => {
    state.beforeRoute = undefined;
  });
  expect(first.out).toContain("Connected to");
  expect(first.code, first.out).toBe(0);
  expect(humanSteps(first.out)).toBe(0);

  const pending = JSON.parse(await readFile(ledger, "utf8"));
  expect(pending.reportAfter).toBeDefined();
  pending.reportAfter = 0;
  await writeFile(ledger, JSON.stringify(pending));
  await zack(["prime"]);
  const connection = async () =>
    resultBody((await zack(["me", "--json"])).out).data.connection;
  await vi.waitFor(
    async () =>
      expect((await connection()).hooks).toMatchObject({
        "claude-code": "ready",
        cursor: "ready",
      }),
    { timeout: 15000 },
  );
  // Pasted again into the same agent: nothing happens, and it says so.
  const again = await zack(["connect", ...args], {
    ZACK_PAIRING_CODE: copied.code,
  });
  expect(again.code, again.out).toBe(0);
  expect(again.out).toContain("Already connected");
  expect(humanSteps(again.out)).toBe(0);
  expect((await zack(["hook", "remove"])).code).toBe(0);
  await vi.waitFor(async () => expect((await connection()).hooks).toEqual({}), {
    timeout: 15000,
  });
  const service = join(home, ".local/state/zack/runner/default");
  await mkdir(service, { recursive: true });
  await writeFile(join(service, "service.json"), '{"installed":true}');
  expect((await zack(["connect", "--remove"])).code).toBe(0);
  expect((await connection()).wakeCheck.runnerExpected).toBe(false);
}, 180_000);

it("relays one sentence and never asks for a token when a code is spent", async () => {
  const copied = await copyPrompt();
  const args = await playbookCommand(`${origin}/a/pair`);
  const { pairExchange } = await import("./pair.server");
  // Someone else used it first.
  await pairExchange(
    new Request(`${origin}/api/v1/pair`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: copied.code, client_name: "Erster" }),
    }),
    origin,
  );
  await rm(join(home, ".config"), { recursive: true, force: true });
  const result = await zack(["connect", ...args], {
    ZACK_PAIRING_CODE: copied.code,
  });
  expect(result.code).toBe(2);
  expect(result.out).toContain(
    "Copy a new prompt from Agents in Zack and give it to me.",
  );
  expect(result.out).not.toMatch(/Enter .*token|zk_/i);
}, 180_000);

it("leaves a person's own sign-in alone and connects the agent in its own profile", async () => {
  const { sessionIdentity } = await import("./auth.server");
  const actor = (await sessionIdentity(new Headers({ cookie }), false))?.actor;
  if (!actor) throw new Error("no session");
  const personal = (await callOp(
    { db: state.runtime?.db as Db, actor, via: "ui", now: new Date(), origin },
    "token.create",
    { name: "Tonis Skripte" },
  )) as { token: string };
  await rm(join(home, ".config"), { recursive: true, force: true });
  const copied = await copyPrompt();
  const args = await playbookCommand(`${origin}/a/pair`);
  const result = await zack(["connect", ...args], {
    ZACK_TOKEN: personal.token,
    ZACK_PAIRING_CODE: copied.code,
  });
  expect(result.code, result.out).toBe(0);
  expect(result.out).not.toContain("Already connected");
  expect(result.out).toContain("Profile agent");
  expect(humanSteps(result.out)).toBe(0);
  // The agent is a connection Toni can see and end; Toni's token still works.
  const list = (await callOp(
    { db: state.runtime?.db as Db, actor, via: "ui", now: new Date() },
    "connection.list",
    {},
  )) as { pairing: string | null }[];
  expect(list.some((row) => row.pairing === copied.id)).toBe(true);
  const me = await fetch(`${origin}/api/v1/op/me`, {
    method: "POST",
    headers: {
      authorization: `Bearer ${personal.token}`,
      "content-type": "application/json",
    },
    body: "{}",
  });
  expect(me.status).toBe(200);
}, 180_000);

it("never overwrites a sign-in saved in a named profile", async () => {
  await rm(join(home, ".config"), { recursive: true, force: true });
  const dir = join(home, ".config", "zack");
  await mkdir(dir, { recursive: true });
  const saved = { url: origin, token: "zk_saved_by_a_person" };
  await writeFile(join(dir, "profile-work.json"), JSON.stringify(saved));
  const copied = await copyPrompt();
  const args = await playbookCommand(`${origin}/a/pair`);
  const result = await zack(["--profile", "work", "connect", ...args], {
    ZACK_PAIRING_CODE: copied.code,
  });
  expect(result.code, result.out).toBe(0);
  expect(result.out).toContain("Profile work-agent");
  expect(
    JSON.parse(await readFile(join(dir, "profile-work.json"), "utf8")),
  ).toEqual(saved);
  const agent = JSON.parse(
    await readFile(join(dir, "profile-work-agent.json"), "utf8"),
  );
  expect(agent.oauth).toBeDefined();
  expect(agent.token).toBeUndefined();
}, 180_000);

it("resumes the same browser approval and stops on expiry, including a late click", async () => {
  const { schema } = await import("@zack/core");
  const code = await startApproval("expiry");
  const other = await startApproval("other-agent");
  expect((await decide(other)).ok).toBe(true);
  expect((await waitForCode("expiry", code)).code).toBe(10);
  expect((await waitForCode("other-agent", other)).code).toBe(0);
  await database.db
    .update(schema.deviceCode)
    .set({ expiresAt: new Date(Date.now() - 1_000), lastPolledAt: null })
    .where(eq(schema.deviceCode.userCode, code));
  const expired = await waitForCode("expiry", code);
  expect(expired.code, expired.out).toBe(2);
  expect(JSON.parse(expired.out).data).toMatchObject({ state: "expired" });
  expect(JSON.parse(expired.out).next).toEqual([]);
  expect((await decide(code)).ok).toBe(false);
  expect((await waitForCode("expiry", code)).code).toBe(2);
  const credentials = await zack(["--profile", "expiry", "me", "--json"]);
  expect(credentials.code).not.toBe(0);
}, 180_000);

it("gives concurrent starts on one profile separate requests and rejects stale continuations", async () => {
  const profile = "concurrent";
  const [first, second] = await Promise.all([
    startApproval(profile),
    startApproval(profile),
  ]);
  expect(first).not.toBe(second);

  const replacement = await startApproval(profile, "--new");
  expect([first, second]).not.toContain(replacement);
  // Approving an earlier link cannot allow its agent to consume the replacement.
  expect((await decide(first)).ok).toBe(true);
  for (const code of [first, second]) {
    const stale = await waitForCode(profile, code);
    expect(stale.code, stale.out).toBe(2);
    expect(JSON.parse(stale.out).data).toMatchObject({ state: "superseded" });
    expect(JSON.parse(stale.out).next).toEqual([]);
  }
  expect((await decide(replacement)).ok).toBe(true);
  const fresh = await waitForCode(profile, replacement);
  expect(fresh.code, fresh.out).toBe(0);
  // Neither older grant shares the current OAuth client or machine label.
  expect((await decide(second)).ok).toBe(true);
  const stillConnected = await zack(["--profile", profile, "me", "--json"]);
  expect(stillConnected.code, stillConnected.out).toBe(0);
}, 180_000);

it("receives an approved token even when the response outlasts the requested wait", async () => {
  const code = await startApproval("slow-confirmation");
  expect((await decide(code)).ok).toBe(true);
  state.tokenDelay = 1_500;
  try {
    const result = await resume("slow-confirmation", code, "1");
    expect(result.code, result.out).toBe(10);
    expect(state.tokenPollAt).toBeGreaterThan(0);
    expect(Date.now() - state.tokenPollAt).toBeLessThan(9_000);
    expect(resultBody(result.out).data.state).toBe("approved");
  } finally {
    state.tokenDelay = 0;
    state.tokenPollAt = 0;
  }
}, 180_000);

it.skipIf(
  process.platform !== "linux" ||
    existsSync("/.dockerenv") ||
    existsSync("/run/.containerenv"),
)(
  "installs the personal-machine runner from the saved approval profile",
  async () => {
    const name = "personal-machine";
    const code = await startApproval(name);
    expect((await decide(code)).ok).toBe(true);
    const bin = join(home, "fake-bin");
    const calls = join(home, "systemctl-calls");
    await mkdir(bin, { recursive: true });
    await writeFile(
      join(bin, "systemctl"),
      '#!/bin/sh\nprintf "%s\\n" "$*" >> "$ZACK_TEST_SYSTEMCTL"\n',
      { mode: 0o700 },
    );
    await writeFile(join(bin, "loginctl"), "#!/bin/sh\nprintf 'yes\\n'\n", {
      mode: 0o700,
    });
    const env = {
      PATH: `${bin}:${process.env.PATH}`,
      XDG_RUNTIME_DIR: join(home, "runtime"),
      ZACK_TEST_SYSTEMCTL: calls,
      ZACK_URL: "https://other.example.test",
      ZACK_RUNNER: "on",
    };
    const approved = await resume(name, code);
    expect(resultBody(approved.out).data.state).toBe("approved");
    const result = await finish(name, code, env, true);
    expect(result.code, result.out).toBe(0);
    expect(resultBody(result.out).data.runner.state, result.out).toBe(
      "installed",
    );
    expect(await readFile(calls, "utf8")).toContain("enable --now");
  },
  180_000,
);
