import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, afterEach, beforeAll, beforeEach } from "vitest";
import { createZackClient } from "../../packages/client/src/index.ts";
import { createTestDb } from "../../packages/core/src/db/testing.ts";
import { getFile, storeFile } from "../../packages/core/src/files.ts";
import {
  type Actor,
  type OpContext,
  provisionActor,
  schema,
} from "../../packages/core/src/index.ts";
import { invokeOp } from "../../packages/core/src/ops/index.ts";
import { compareFolders, exportVault } from "./export.ts";
import { type ImportOptions, importVault } from "./import.ts";
import { sampleVault, writeVault } from "./sample.ts";
import type { Remote } from "./zack.ts";

export let database: Awaited<ReturnType<typeof createTestDb>>;
export let owner: Actor;
export let home: string;
export let vault: string;
let clock = Date.parse("2026-12-08T09:00:00Z");
export let calls: string[] = [];
let round = 0;
export let page: string;

/** The operations and file routes as the server runs them, without HTTP. */
export function remoteOf(
  actor: Actor,
  /** Runs before each call; true loses the connection. */
  breakAt?: (call: string, input: unknown) => unknown,
): Remote {
  const context = (): OpContext => {
    clock += 1000;
    return {
      db: database.db,
      actor,
      via: "api",
      now: new Date(clock),
      origin: "https://zack.example.test",
    };
  };
  return {
    zack: createZackClient(async (path, input) => {
      const name = decodeURIComponent(path.slice(path.lastIndexOf("/") + 1));
      calls.push(name);
      if ((await breakAt?.(name, input)) === true)
        throw new Error("connection lost");
      return invokeOp(context(), name, input);
    }),
    async upload(name, mime, data) {
      calls.push("upload");
      await breakAt?.("upload", name);
      return (
        await storeFile(context(), { name, mime, data: Buffer.from(data) })
      ).id;
    },
    async download(id) {
      const { name, data } = await getFile(context(), id);
      return { name, data };
    },
  };
}
export let zack: Remote;
export const run = (options: Partial<ImportOptions> = {}) =>
  importVault({ folder: vault, remote: zack, page, parallel: 1, ...options });
export const wrote = () =>
  calls.filter((name) => !/^(?:me|doc\.(?:list|get))$/.test(name));
export const put = (path: string, text: string) =>
  writeFile(join(vault, path), text);
export const text = (path: string) => readFile(join(vault, path), "utf8");
export const get = (slug: string) => zack.zack.doc.get({ slug });
let exports = 0;
export async function roundTrip() {
  const out = join(home, `out-${++exports}`);
  const report = await exportVault(zack, page, out, 1);
  return { out, report, ...(await compareFolders(vault, out)) };
}

beforeAll(async () => {
  home = await mkdtemp(join(tmpdir(), "obsidian-"));
}, 60_000);
afterAll(() => rm(home, { recursive: true, force: true }));
beforeEach(async () => {
  database = await createTestDb();
  const [user] = await database.db
    .insert(schema.user)
    .values([{ id: "owner", name: "Owner", email: "owner@example.test" }])
    .returning();
  owner = await provisionActor(database.db, user);
  zack = remoteOf(owner);
  round++;
  vault = join(home, `Garden ${round}`);
  page = `garden-${round}`;
  await writeVault(vault, sampleVault);
  calls = [];
}, 60_000);
afterEach(() => database?.close());

export const forget = () => {
  calls = [];
};

/** The packed files a top page links to. */
export const stateIds = (body: string) =>
  [...(/\nImport state: .*/.exec(body)?.[0] ?? "").matchAll(/files\/([\w-]+)/g)]
    .map((match) => match[1])
    .sort();
