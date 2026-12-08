import { createHash, randomBytes, randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { FakeStore, OnePassword } from "../../cli/src/key-store.ts";
import {
  type Call,
  deviceKey,
  releaseKey,
  runKey,
} from "../../cli/src/keys.ts";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  EventBus,
  type OpContext,
  provisionActor,
  schema,
} from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor, member: Actor, agent: Actor;
let dir: string;
let now = new Date();
const trace: unknown[] = [];
const pushes: string[] = [];
const jobs: Promise<void>[] = [];
const bus = new EventBus();
bus.subscribe((event) => trace.push(event));
function client(actor: Actor): Call {
  const ctx = (): OpContext => ({
    db: database.db,
    actor,
    via: "api",
    now,
    bus,
    background: (job) => jobs.push(job),
    push: {
      publicKey: "demo",
      origin: "https://broker.example.test",
      async send(_, payload) {
        pushes.push(payload);
        return 201;
      },
    },
  });
  return (name, input) => {
    trace.push({ name, input });
    const result = callOp(ctx(), name, input);
    result.then(
      (data) => trace.push(data),
      (error) => trace.push(String(error)),
    );
    return result;
  };
}
beforeAll(async () => {
  database = await createTestDb();
  dir = await mkdtemp(join(process.cwd(), ".keys-demo-"));
  vi.stubEnv("ZACK_KEY_STORE", "fake");
  vi.stubEnv("ZACK_REQUEST_SECRET_KEY", randomBytes(32).toString("base64"));
  const [a, b] = await database.db
    .insert(schema.user)
    .values(
      ["keeper", "reader"].map((id) => ({
        id,
        name: id,
        email: `${id}@example.test`,
      })),
    )
    .returning();
  owner = await provisionActor(database.db, a);
  member = await provisionActor(database.db, b);
  await client(member)("agent.create", { handle: "reader-agent" });
  [agent] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "reader-agent"));
  await client(owner)("push.subscribe", {
    endpoint: "https://fcm.googleapis.com/fcm/send/demo-keys",
    p256dh: "a".repeat(87),
    auth: "b".repeat(22),
    device: "demo",
  });
}, 30000);
afterAll(async () => {
  await Promise.all(jobs);
  await database?.close();
  if (dir) await rm(dir, { recursive: true, force: true });
  vi.unstubAllEnvs();
});
const digest = (value: string) =>
  createHash("sha256").update(value).digest("hex");
async function captureDatabase() {
  const tables = await database.db.execute<{ tablename: string }>(
    sql`select tablename from pg_tables where schemaname='public'`,
  );
  for (const { tablename } of tables.rows)
    trace.push(
      (
        await database.db.execute(
          sql`select * from ${sql.identifier(tablename)}`,
        )
      ).rows,
    );
}
it("binds Inbox consent to one device, releases locally, expires, and repeats under a human rule without exposing store material", async () => {
  const a = client(owner),
    b = client(agent);
  const logs = [
    vi.spyOn(console, "log"),
    vi.spyOn(console, "error"),
    vi.spyOn(console, "warn"),
  ];
  const stdout = vi
    .spyOn(process.stdout, "write")
    .mockImplementation(() => true);
  const stderr = vi
    .spyOn(process.stderr, "write")
    .mockImplementation(() => true);
  const store = new FakeStore(join(dir, "store"));
  const minted = vi.spyOn(store, "release");
  try {
    await a("key.create", {
      bundle: "staging",
      vault: "test-vault",
      variables: ["SEARCH_KEY"],
      rotationUrl: "https://provider.example/settings",
      purpose: "Staging index",
      lowRisk: true,
    });
    const device = (await deviceKey(dir)).x;
    if (!device) throw new Error("Missing test device.");
    const input = {
      bundle: "staging",
      reason: "Index documents",
      minutes: 5,
      device,
      machine: "worker-a",
    };
    const req = await b("key.request", input);
    expect(req.automatic).toBe(false);
    const card = await database.db.query.inboxItem.findFirst({
      where: eq(schema.inboxItem.requestId, req.id),
    });
    expect(card?.actorId).toBe(owner.id);
    const frozen = await database.db.query.request.findFirst({
      where: eq(schema.request.id, req.id),
    });
    expect(frozen?.approval?.payload?.values).toEqual(
      expect.arrayContaining([
        { name: "device", value: device },
        { name: "recipient", value: agent.handle },
        { name: "machine", value: "worker-a" },
        { name: "minutes", value: 5 },
      ]),
    );
    await expect(a("key.reserve", { id: req.id })).rejects.toThrow("approval");
    await expect(
      client(member)("request.answer", { id: req.id, verdict: "yes" }),
    ).rejects.toThrow("addressed");
    await a("request.answer", { id: req.id, verdict: "yes" });
    await expect(b("key.reserve", { id: req.id })).rejects.toThrow("owner");
    await releaseKey(a, store, "fake", req.id);
    await expect(a("key.reserve", { id: req.id })).rejects.toThrow("approval");
    await captureDatabase();
    await expect(
      b("key.pickup", { bundle: "staging", device: "A".repeat(43) }),
    ).rejects.toThrow("device");
    const value = `demo-${digest("test-vault/SEARCH_KEY")}`;
    const program = [
      process.execPath,
      "-e",
      "console.log('injection checked'); process.exit(require('crypto').createHash('sha256').update(process.env.SEARCH_KEY).digest('hex') === process.argv[1] ? 0 : 1)",
      digest(value),
    ];
    expect(await runKey(b, store, "fake", "staging", program, dir)).toBe(0);
    const grant = await b("key.pickup", { bundle: "staging", device });
    await expect(b("secret.get", { ref: grant.ref })).rejects.toThrow(
      "already fetched",
    );
    now = new Date(+now + 6 * 60000);
    const clock = vi.spyOn(Date, "now").mockReturnValue(+now);
    try {
      const token = await minted.mock.results[0].value;
      await expect(store.run(grant, token, program)).rejects.toThrow("expired");
    } finally {
      clock.mockRestore();
    }
    await a("sweep", {});
    await expect(
      runKey(b, store, "fake", "staging", program, dir),
    ).rejects.toThrow("active release");
    const person = member.handle;
    await a("key.grant", { bundle: "staging", person });
    await expect(
      b("key.rule", { bundle: "staging", person, maxMinutes: 5 }),
    ).rejects.toThrow("human bundle owner");
    await a("key.rule", { bundle: "staging", person, maxMinutes: 5 });
    expect((await b("key.request", { ...input, minutes: 6 })).automatic).toBe(
      false,
    );
    const automatic = await b("key.request", input);
    expect(automatic.automatic).toBe(true);
    expect(
      await database.db.query.inboxItem.findFirst({
        where: eq(schema.inboxItem.requestId, automatic.id),
      }),
    ).toBeUndefined();
    await releaseKey(a, store, "fake", automatic.id);
    expect(await runKey(b, store, "fake", "staging", program, dir)).toBe(0);
    const revoked = await a("key.revoke", { bundle: "staging", person });
    expect(revoked.rotate).toEqual(["SEARCH_KEY"]);
    for (const account of revoked.accounts)
      await store.revoke(account.slice(5));
    await expect(
      runKey(b, store, "fake", "staging", program, dir),
    ).rejects.toThrow("active release");
    await Promise.all(jobs);
    expect(pushes.some((p) => p.includes(req.id))).toBe(true);
    expect(pushes.some((p) => p.includes("abgelaufen"))).toBe(true);
    await captureDatabase();
    const recorded = JSON.stringify([
      trace,
      stdout.mock.calls,
      stderr.mock.calls,
      pushes,
      logs.map((spy) => spy.mock.calls),
    ]);
    expect(JSON.stringify(stdout.mock.calls)).toContain("injection checked");
    const tokens = await Promise.all(
      minted.mock.results.map((result) => result.value),
    );
    expect(tokens).toHaveLength(2);
    for (const needle of [value, ...tokens])
      expect(recorded.includes(needle)).toBe(false);
  } finally {
    for (const spy of logs) spy.mockRestore();
    stdout.mockRestore();
    stderr.mockRestore();
  }
}, 30000);

it("withdraws a replaced public key until a workspace owner verifies the new fingerprint", async () => {
  const a = client(owner),
    m = client(member),
    b = client(agent);
  const ssh = () =>
    `ssh-ed25519 ${Buffer.concat([Buffer.from("0000000b7373682d6564323535313900000020", "hex"), randomBytes(32)]).toString("base64")}`;
  const first = ssh(),
    second = ssh();
  await expect(
    m("key.ssh-register", { publicKey: "-----BEGIN PRIVATE KEY-----" }),
  ).rejects.toThrow("Private keys");
  await expect(b("key.ssh-register", { publicKey: first })).rejects.toThrow(
    "person",
  );
  const pending = await m("key.ssh-register", {
    publicKey: `${first} ignored comment`,
  });
  expect(await b("key.ssh-confirmed", { person: member.handle })).toEqual([]);
  await a("request.answer", { id: pending.requestId, verdict: "yes" });
  expect(await b("key.ssh-confirmed", { person: member.handle })).toEqual([
    first,
  ]);
  await m("key.ssh-register", { publicKey: second });
  expect(await b("key.ssh-confirmed", { person: member.handle })).toEqual([]);
});
it("matches the documented op transcript and isolates provider diagnostics", async () => {
  const calls: { args: string[]; env: NodeJS.ProcessEnv }[] = [];
  const store = new OnePassword((args, env) => {
    calls.push({ args, env });
    return { status: 0, output: "ops_fixture" };
  });
  const clock = vi.spyOn(Date, "now").mockReturnValue(0);
  try {
    const grant = {
      id: "demo",
      vault: "search",
      expiresAt: new Date(60000).toISOString(),
      variables: ["SEARCH_KEY"],
    };
    await store.check();
    const token = await store.release(grant);
    expect(await store.run(grant, token, ["worker", "--flag"])).toBe(0);
    expect(calls.map((c) => c.args)).toEqual([
      ["--help"],
      [
        "service-account",
        "create",
        "zack-demo",
        "--vault",
        "search:read_items",
        "--expires-in",
        "60s",
        "--raw",
      ],
      [
        "run",
        "--",
        process.execPath,
        "-e",
        expect.stringContaining("delete process.env.OP_SERVICE_ACCOUNT_TOKEN"),
        "--",
        "worker",
        "--flag",
      ],
    ]);
    expect(calls[2].env).toMatchObject({
      OP_SERVICE_ACCOUNT_TOKEN: "ops_fixture",
      SEARCH_KEY: "op://search/environment/SEARCH_KEY",
    });
    expect(await store.revoke("demo")).toContain("1Password service account");
    const failed = new OnePassword(() => ({
      status: 1,
      output: "sensitive diagnostic",
    }));
    await expect(failed.release(grant)).rejects.toThrow(
      /^Service account creation was not confirmed/,
    );
  } finally {
    clock.mockRestore();
  }
});

it("requires fresh consent after scope changes and keeps high-risk bundles out of automatic release", async () => {
  const a = client(owner),
    m = client(member);
  await a("key.create", {
    bundle: "restricted",
    vault: "blue",
    variables: ["SERVICE_KEY"],
    rotationUrl: "https://provider.example/settings",
    purpose: "Private service",
  });
  await expect(
    a("key.rule", {
      bundle: "restricted",
      person: member.handle,
      maxMinutes: 5,
    }),
  ).rejects.toThrow("low-risk");
  const device = (await deviceKey(dir)).x;
  if (!device) throw new Error("Missing test device.");
  const row = await m("key.request", {
    bundle: "restricted",
    device,
    minutes: 1,
    machine: "bench",
    reason: "Check service",
  });
  await a("request.answer", { id: row.id, verdict: "yes" });
  await a("key.update", { bundle: "restricted", vault: "green" });
  await expect(a("key.reserve", { id: row.id })).rejects.toThrow(
    "fresh access",
  );
  await a("key.archive", { bundle: "restricted" });
  await expect(
    m("key.request", {
      bundle: "restricted",
      device,
      minutes: 1,
      machine: "bench",
      reason: "Check service",
    }),
  ).rejects.toThrow("archived");
  vi.stubEnv("ZACK_KEY_STORE", "");
  try {
    await expect(m("key.list", {})).rejects.toThrow("disabled");
  } finally {
    vi.stubEnv("ZACK_KEY_STORE", "fake");
  }
});

it("binds a managed run to its registered worker and rejects a different release target", async () => {
  const a = client(owner),
    b = client(agent);
  const workerId = randomUUID();
  await b("worker.pulse", {
    workerId,
    machine: "bench.example.test",
    platform: "linux",
    version: "demo",
    harnesses: ["fixture"],
    dailyCap: 20,
    concurrency: 1,
    allowedDirectories: 0,
  });
  const task = await a("task.create", {
    title: "Check staging on the worker",
    assignee: agent.handle,
  });
  const future = new Date(+now + 3600000).toISOString();
  const [run] = await database.db
    .insert(schema.agentRun)
    .values({
      agentId: agent.id,
      taskId: task.id,
      workerId,
      runner: "bench",
      executor: "codex",
      leaseUntil: future,
      deadline: future,
    })
    .returning();
  const device = (await deviceKey(dir)).x;
  if (!device) throw new Error("Missing test device.");
  const access = {
    bundle: "staging",
    device,
    minutes: 1,
    reason: "Check staging",
    task: task.num,
  };
  await expect(
    b("key.request", { ...access, machine: "different" }),
  ).rejects.toThrow("registered worker");
  const req = await b("key.request", {
    ...access,
    machine: "bench.example.test",
  });
  const frozen = await database.db.query.request.findFirst({
    where: eq(schema.request.id, req.id),
  });
  expect(frozen?.approval?.payload?.values).toContainEqual({
    name: "worker",
    value: workerId,
  });
  await a("request.answer", { id: req.id, verdict: "yes" });
  await database.db
    .update(schema.agentRun)
    .set({ workerId: null })
    .where(eq(schema.agentRun.id, run.id));
  await expect(a("key.reserve", { id: req.id })).rejects.toThrow("run ended");
});
