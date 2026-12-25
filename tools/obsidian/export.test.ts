import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { expect, it } from "vitest";
import { sampleVault } from "./sample.ts";
import {
  database,
  get,
  owner,
  put,
  remoteOf,
  roundTrip,
  run,
  zack,
} from "./testing.ts";

it("finishes an import that stopped half-way", async () => {
  let creates = 0;
  const broken = remoteOf(
    owner,
    (call) => call === "doc.create" && ++creates > 12,
  );
  const first = await run({ remote: broken });
  expect(first.failed.length).toBeGreaterThan(5);
  const second = await run();
  expect(second.failed).toEqual([]);
  expect(second.conflicts).toEqual([]);
  expect((await roundTrip()).differences).toHaveLength(2);

  // The same for a refresh, with the vault changing once more in between.
  await put("Plants/Basil.md", "Two.\n");
  await put("Plants/Tomato.md", "Two.\n");
  const stuck = remoteOf(
    owner,
    (call) => call === "doc.update" && ++creates > 16,
  );
  creates = 15;
  expect(
    (await run({ remote: stuck }).catch(() => undefined))?.failed.length ?? 1,
  ).toBeGreaterThan(0);
  await put("Plants/Basil.md", "Three.\n");
  creates = 15;
  await run({ remote: stuck }).catch(() => undefined);
  await put("Plants/Basil.md", "Four.\n");
  const last = await run();
  expect(last.conflicts).toEqual([]);
  expect((await get("basil")).bodyMd).toContain("Four.");
  expect((await get("tomato")).bodyMd).toContain("Two.");
});

it("exports what people made in Zack", async () => {
  await run();
  const { zack: api } = zack;
  const id = await zack.upload("new photo.png", "image/png", Buffer.from("x"));
  await api.doc.create({
    slug: "made-here",
    title: "Made here: yes?",
    parent: "plants",
    aliases: ["Other name"],
    bodyMd: `See [Basil](/wiki/basil), [the plan](/wiki/watering-plan#Summer).\n\n![](/api/v1/files/${id})\n`,
  });
  await api.doc.create({
    slug: "below",
    title: "Below",
    parent: "made-here",
    bodyMd: "Child of [Made here: yes?](/wiki/made-here)\n",
  });
  await api.doc.update({
    slug: "ada-fern",
    title: "Ada Fern",
    aliases: ["ada", "treasurer", "the bank"],
  });
  await api.doc.remember({
    doc: "ben-moss",
    text: "Bought a new mower.",
    source: "chat",
  });
  await api.doc.move({ slug: "basil", parent: "tools" });
  const { out, report } = await roundTrip();
  expect(report.failed).toEqual([]);
  expect(report.added.sort()).toEqual([
    "Plants/Made here- yes-.md",
    "Plants/Made here- yes-/Below.md",
  ]);
  const read = (path: string) => readFile(join(out, path), "utf8");
  expect(await read("Plants/Made here- yes-.md")).toBe(
    '---\ntitle: "Made here: yes?"\naliases:\n  - other name\n---\nSee [[Basil]], [[Watering plan#Summer|the plan]].\n\n![[new photo.png]]\n',
  );
  expect(await read("attachments/new photo.png")).toBe("x");
  expect(await read("People/Ada Fern.md")).toBe(
    "---\ntitle: Ada Fern\naliases:\n  - Ada\n  - Treasurer\n  - the bank\ntags: person\n---\nKeeps the money. Friend of [[Ben Moss]].\n",
  );
  expect(await read("People/Ben Moss.md")).toContain(
    "## Log\n\n- 2026-12-08 (note, chat): Bought a new mower.",
  );
  expect(await read("Tools/Basil.md")).toBe(sampleVault["Plants/Basil.md"]);
  // A refresh leaves pages people made alone.
  const again = await run();
  expect(again.archived).toEqual([]);
  expect((await get("made-here")).archivedAt).toBeNull();
});

it("refuses an agent's token and a page that is not an import", async () => {
  await zack.zack.agent.create({ handle: "helper", name: "Helper" });
  const helper = await database.db.query.actor.findFirst({
    where: (actor, { eq }) => eq(actor.handle, "helper"),
  });
  if (!helper) throw new Error("no agent");
  await expect(run({ remote: remoteOf(helper) })).rejects.toThrow(
    "personal token",
  );
  await zack.zack.doc.create({ slug: "mine", title: "Mine", bodyMd: "Text" });
  await expect(run({ page: "mine" })).rejects.toThrow("not an Obsidian import");
  await expect(roundTrip()).rejects.toThrow("There is no page");
});

it("reports files over 10 MB and leaves them out", async () => {
  await put("Files/film.mp4", "x".repeat(10 * 1024 * 1024 + 1));
  await put("Long.md", "y".repeat(9.5 * 1024 * 1024));
  const report = await run({ remote: undefined, dryRun: true });
  expect(report.tooLarge.map(({ path }) => path)).toEqual([
    "Files/film.mp4",
    "Long.md",
  ]);
});
