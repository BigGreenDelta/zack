import { mkdtemp, readFile, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, it } from "vitest";
import { childOwner, LineStore, ownerAlive } from "./line-state.ts";

it.runIf(process.platform === "linux")(
  "distinguishes a reused process id from a surviving child",
  async () => {
    const owner = childOwner(process.ppid);
    const stat = await readFile(`/proc/${owner.pid}/stat`, "utf8");
    expect(owner.startTicks).toMatch(/^\d+$/);
    expect(owner.startTicks).toBe(
      stat.replace(/^[\s\S]*\) /, "").split(" ")[19],
    );
    expect(ownerAlive(owner)).toBe(true);
    expect(ownerAlive({ ...owner, startTicks: "-1" })).toBe(false);
    expect(ownerAlive({ pid: owner.pid, booted: owner.booted })).toBe(true);
  },
);

it("keeps the main conversation readable through an upgrade and downgrade", async () => {
  const home = await mkdtemp(join(tmpdir(), "line-"));
  const path = join(home, "state.json");
  const message = {
    id: "main",
    text: "Question",
    replyTo: null,
    at: new Date().toISOString(),
    confirmed: false,
    runs: 0,
  };
  const old = {
    instance: "listener",
    session: { id: "prior", started: true },
    queue: [message],
    outbox: [{ ref: "previous.1", text: "Answer" }],
    done: ["previous"],
    language: "en",
  };
  await writeFile(path, JSON.stringify(old));
  const store = await LineStore.open(home);
  await store.useProgram("First");
  await store.change((data) => {
    data.queue.unshift({ ...message, id: "one", thread: "1" });
    data.queue.push({ ...message, id: "two", thread: "2" });
    data.outbox.unshift({ ref: "topic.1", text: "Other", thread: "2" });
  });
  const saved = JSON.parse(await readFile(path, "utf8"));
  const again = await LineStore.open(home);
  expect(again.data.queue.map((m) => m.id)).toEqual(["one", "main", "two"]);
  expect(again.data.outbox).toContainEqual(store.data.outbox[0]);
  // An older listener reads and rewrites just these fields.
  const older = Object.fromEntries(
    Object.keys(old).map((key) => [key, saved[key]]),
  );
  expect(older).toEqual(old);
  await writeFile(path, JSON.stringify(older));
  expect((await LineStore.open(home)).data).toMatchObject(old);
});

it("keeps the main and topic sessions separate for each program", async () => {
  const home = await mkdtemp(join(tmpdir(), "line-"));
  const store = await LineStore.open(home);
  await store.useProgram("First");
  const first = [store.session(), store.session("1"), store.session("2")];
  await store.useProgram("Second");
  const second = [store.session(), store.session("1"), store.session("2")];
  expect(new Set([...first, ...second].map((s) => s.id)).size).toBe(6);
  await store.useProgram("First");
  const again = await LineStore.open(home);
  expect([again.session(), again.session("1"), again.session("2")]).toEqual(
    first,
  );
  await again.freshSession("1");
  await again.useProgram("Second");
  expect(again.session("1")).not.toEqual(second[1]);
  expect(again.session("2")).toEqual(second[2]);
  expect(again.session()).toEqual(second[0]);
});
