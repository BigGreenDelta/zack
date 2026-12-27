import { readFile, rm } from "node:fs/promises";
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
  text,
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
  expect((await get("watering-plan")).bodyMd).toMatch(
    /\nBack to .*\n\n## Details\n\n- Date: 2026-05-02\n- Due: 2026-06-01\n- Status: draft\n- Tags: #water, #plan\/summer\n\n### Related pages\n\n- \[Tomato\]\(\/wiki\/tomato\)$/,
  );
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
  // The section is no part of the note, also when someone wrote around it.
  const home = (await get("home")).bodyMd;
  expect(home).toContain("\n\n## Details\n\n- Created: 2026-03-01\n");
  await doc.update({
    slug: "home",
    bodyMd: `${home.replace("Welcome.", "Hello.")}\n\nWritten below.\n`,
  });
  await doc.remember({ doc: "ada-fern", text: "Moved.", source: "chat" });
  const { out, report } = await roundTrip();
  expect(report.changed.sort()).toEqual([
    "Home.md",
    "People/Ada Fern.md",
    "Plants/Basil.md",
  ]);
  const changed = await readFile(join(out, "Home.md"), "utf8");
  expect(changed).toBe(
    `${(await text("Home.md")).replace("Welcome.", "Hello.")}\n\nWritten below.\n`,
  );
  expect(await readFile(join(out, "People/Ada Fern.md"), "utf8")).toBe(
    `${await text("People/Ada Fern.md")}\n## Log\n\n- 2026-12-08 (note, chat): Moved.\n`,
  );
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
  for (const slug of ["basil", "spade", "people", "watering-plan"]) {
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
    "watering-plan",
  ]);
  await areNormal();
  expect((await get("basil")).bodyMd).toContain("Written in Zack.");
  // Its box is gone, so the properties are said at the end.
  expect((await get("watering-plan")).bodyMd).toMatch(
    /Written in Zack\.\n\n## Details\n\n- Date: 2026-05-02\n/,
  );
  expect((await get("sub")).bodyMd).toBe("S");
  expect((await get(page)).bodyMd).toContain("Import state:");
  const { out, report: back } = await roundTrip();
  expect(back.changed.sort()).toEqual([
    "Plants/Basil.md",
    "Tools/Spade.md",
    "Watering plan.md",
  ]);
  expect(await readFile(join(out, "Watering plan.md"), "utf8")).toBe(
    `${await text("Watering plan.md")}\nWritten in Zack.\n\n`,
  );
});

const skip = ["Home.md", "Journal/", "Files/nobody links here.txt"];
const keep = ["Journal/2026/2026-05-01.md"];
const skipped = [
  "Home.md",
  "Journal/2025/2025-12-31.md",
  "Journal/2026/2026-05-02.md",
];

it("leaves notes out and archives their pages", async () => {
  await put(
    "Plants/Fern.md",
    "---\nrelated: ['[[Home]]', '[[Basil]]']\n---\nSee [[Home|the start]].\n",
  );
  // The same text as a note that is left out: still another note.
  await put("Plants/Rain.md", await text("Journal/2026/2026-05-02.md"));
  await run();
  await rm(join(vault, "Plants/Rain.md"));
  await put("Plants/Snow.md", await text("Journal/2026/2026-05-02.md"));
  const plan = await run({ final: true, skip, keep, dryRun: true });
  const report = await run({ final: true, skip, keep });
  for (const some of [plan, report]) {
    expect(some.archived.sort()).toEqual([...skipped, "Journal/2025/"].sort());
    expect(some.leftOut).toEqual([...skipped, "Files/nobody links here.txt"]);
    expect(some.renamed).toEqual([
      { from: "Plants/Rain.md", to: "Plants/Snow.md" },
    ]);
  }
  expect(report).toMatchObject({ failed: [], conflicts: [] });
  await areNormal();
  for (const slug of ["home", "2025-12-31", "2026-05-02", "2025"])
    expect((await get(slug)).archivedAt, slug).not.toBeNull();
  for (const slug of ["journal", "2026", "2026-05-01"])
    expect((await get(slug)).archivedAt, slug).toBeNull();
  // The link opens the archived page; the list of related pages has no use for it.
  expect((await get("fern")).bodyMd).toBe(
    "See [the start](/wiki/home).\n\n## Details\n\n### Related pages\n\n- [Basil](/wiki/basil)",
  );
  const { report: back, differences } = await roundTrip();
  expect(back).toMatchObject({ changed: [], added: [], failed: [] });
  expect(back.leftOut.sort()).toEqual(skipped);
  expect(differences.map(({ path }) => path).sort()).toEqual(
    [
      ...settings,
      ...skipped,
      "Files/nobody links here.txt",
      "Journal/2025",
    ].sort(),
  );
});

it("archives what is left out also after it stopped half-way", async () => {
  await run();
  let archived = 0;
  const stuck = remoteOf(
    owner,
    (call) => call === "doc.archive" && ++archived > 1,
  );
  const first = await run({ final: true, skip, keep, remote: stuck });
  expect(first.failed.length).toBe(3);
  const second = await run({ final: true, skip, keep });
  expect(second).toMatchObject({ failed: [], conflicts: [] });
  expect(second.archived).toHaveLength(3);
  for (const slug of ["home", "2025-12-31", "2026-05-02", "2025"])
    expect((await get(slug)).archivedAt, slug).not.toBeNull();
  expect((await roundTrip()).report.leftOut.sort()).toEqual(skipped);
});

it("leaves notes out of a refresh, and takes them back", async () => {
  expect((await run({ skip: ["Home.md"] })).created).toBeGreaterThan(30);
  await expect(get("home")).rejects.toThrow("not found");
  await run();
  const { doc } = zack.zack;
  const { bodyMd } = await get("home");
  expect((await run({ skip: ["Home.md"] })).archived).toEqual(["Home.md"]);
  expect(await run({ skip: ["Home.md"] })).toMatchObject({ archived: [] });
  expect(await run()).toMatchObject({ restored: 1, conflicts: [] });
  // Someone wrote in it: it stays and is listed.
  await doc.update({ slug: "home", bodyMd: `${bodyMd}\nMine.\n` });
  const report = await run({ skip: ["Home.md"] });
  expect(report.archived).toEqual([]);
  expect(report.conflicts).toMatchObject([
    { path: "Home.md", why: "left out, changed in Zack" },
  ]);
});

it("refuses a name that is not in the vault", async () => {
  for (const options of [
    { skip: ["Home"] },
    { skip: ["Journal"] },
    { skip: ["Journal/"], keep: ["Journal/2024/"] },
  ])
    await expect(run(options)).rejects.toThrow("is no note, file or folder");
  expect(wrote()).toEqual([]);
});
