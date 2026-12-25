import { rm } from "node:fs/promises";
import { join } from "node:path";
import { expect, it } from "vitest";
import { schema } from "../../packages/core/src/index.ts";
import {
  database,
  forget,
  get,
  owner,
  page,
  put,
  remoteOf,
  roundTrip,
  run,
  vault,
  wrote,
  zack,
} from "./testing.ts";

const settings = [".obsidian", ".obsidian/app.json"];
const pages = () => database.db.select().from(schema.doc);
async function areNormal() {
  const rows = (await pages()).filter((row) => !row.archivedAt);
  expect(rows.filter((row) => row.fixed)).toEqual([]);
  expect(rows.filter((row) => row.verifyEveryDays === 730)).toEqual([]);
  expect(rows.filter((row) => row.bodyMd.includes("Copy of an"))).toEqual([]);
}

it("turns the imported pages into normal ones", async () => {
  await run();
  const before = (await pages()).length;
  const plan = await run({ final: true, dryRun: true });
  expect(plan.updated).toBeGreaterThan(30);
  const report = await run({ final: true });
  expect(report).toMatchObject({ created: 0, failed: [], conflicts: [] });
  expect(await pages()).toHaveLength(before);
  await areNormal();
  expect((await get("empty")).bodyMd).toBe("");
  const { report: back, differences } = await roundTrip();
  expect(differences.map(({ path }) => path)).toEqual(settings);
  expect(back).toMatchObject({ changed: [], added: [], leftOut: [] });
});

it("refuses to touch pages imported for good", async () => {
  await run({ final: true });
  const { doc } = zack.zack;
  await doc.update({ slug: "basil", bodyMd: "Now written in Zack.\n" });
  await put("Plants/Tomato.md", "Changed in the old vault.\n");
  forget();
  for (const options of [{}, { final: true }, { overwrite: ["all"] }])
    await expect(run(options)).rejects.toThrow("imported for good");
  expect(wrote()).toEqual([]);
  expect((await roundTrip()).report.changed).toEqual(["Plants/Basil.md"]);
});

it("imports for good in one go", async () => {
  expect((await run({ final: true })).failed).toEqual([]);
  await areNormal();
  expect((await roundTrip()).differences.map(({ path }) => path)).toEqual(
    settings,
  );
});

it("finishes a final import that stopped half-way", async () => {
  await run();
  let updates = 0;
  const stuck = remoteOf(
    owner,
    (call) => call === "doc.update" && ++updates > 12,
  );
  expect(
    (await run({ final: true, remote: stuck })).failed.length,
  ).toBeGreaterThan(5);
  await expect(run()).rejects.toThrow("--final");
  expect(await run({ final: true })).toMatchObject({
    failed: [],
    conflicts: [],
  });
  await areNormal();
  expect((await roundTrip()).differences.map(({ path }) => path)).toEqual(
    settings,
  );
});

it("keeps what people wrote in Zack when it imports for good", async () => {
  await run();
  const { doc } = zack.zack;
  for (const slug of ["basil", "spade", "people"]) {
    const { bodyMd } = await get(slug);
    await doc.update({ slug, bodyMd: `${bodyMd}\nWritten in Zack.\n` });
  }
  await doc.create({ slug: "sub", title: "Sub", parent: "2025", bodyMd: "S" });
  await rm(join(vault, "Tools/Spade.md"));
  await rm(join(vault, "Journal/2025"), { recursive: true });
  const report = await run({ final: true });
  expect(report.failed).toEqual([]);
  expect(report.conflicts.map(({ slug }) => slug).sort()).toEqual([
    "basil",
    "people",
    "spade",
  ]);
  await areNormal();
  expect((await get("basil")).bodyMd).toContain("Written in Zack.");
  expect((await get("sub")).bodyMd).toBe("S");
  expect((await get(page)).bodyMd).toContain("Import state:");
  const { report: back } = await roundTrip();
  expect(back.changed.sort()).toEqual(["Plants/Basil.md", "Tools/Spade.md"]);
});
