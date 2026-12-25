import { mkdir, readFile, rename, rm, stat, utimes } from "node:fs/promises";
import { join } from "node:path";
import { expect, it } from "vitest";
import { schema } from "../../packages/core/src/index.ts";
import { reportNames, reportNumbers } from "./report.ts";
import { sampleVault } from "./sample.ts";
import {
  database,
  forget,
  get,
  page,
  put,
  roundTrip,
  run,
  text,
  vault,
  wrote,
  zack,
} from "./testing.ts";

it("brings the sample vault in and back without losing a byte", async () => {
  await mkdir(join(vault, "Empty folder"));
  const old = new Date("2026-02-03T04:05:06Z");
  await utimes(join(vault, "Home.md"), old, old);
  const report = await run();
  expect(report.failed).toEqual([]);
  expect(report.conflicts).toEqual([]);
  expect(report.notText).toEqual(["Odd/Not text.md"]);
  expect(report.keptWhole).toEqual(["Odd/Zero byte.md"]);
  expect(report.skipped).toEqual([".obsidian"]);
  expect(report.unresolved.map(({ target }) => target)).toEqual([
    "Greenhouse ideas",
    "Greenhouse ideas",
    "missing.md",
  ]);
  expect(report.duplicates.map(({ name }) => name)).toEqual(["notes"]);
  expect(report.comments).toEqual(["Journal/2026/2026-05-01.md"]);
  expect(report.aliasesLeftOut.length).toBeGreaterThan(3);
  expect(reportNumbers(report)).not.toContain("Greenhouse");
  expect(reportNames(report)).toContain("Home.md: Greenhouse ideas");

  const { report: back, differences, out } = await roundTrip();
  // Obsidian's own settings are the one thing that stays behind.
  expect(differences).toEqual([
    { path: ".obsidian", what: "only in the first" },
    { path: ".obsidian/app.json", what: "only in the first" },
  ]);
  expect(back).toMatchObject({
    changed: [],
    added: [],
    leftOut: [],
    failed: [],
  });
  expect(back.unchanged).toBe(report.notes);
  expect((await stat(join(out, "Home.md"))).mtime).toEqual(old);
});

it("links to an SVG, which Zack cannot show as a picture", async () => {
  await put(
    "Files/bed plan.svg",
    '<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>',
  );
  await put(
    "Beds.md",
    "![[bed plan.svg]]\n![[bed plan.svg|300]]\n![](Files/bed%20plan.svg)\n![Plan](Files/bed%20plan.svg)\n![Plan|300](Files/bed%20plan.svg)\n![|300](Files/bed%20plan.svg)\n![Beds|30x20](Files/bed%20plan.svg)\n",
  );
  await run();
  const { bodyMd } = await get("beds");
  expect(bodyMd).not.toContain("![");
  expect(bodyMd.match(/\[[^\]]*\]\(\/api\/v1\/files\//g)).toEqual([
    "[bed plan.svg](/api/v1/files/",
    "[bed plan.svg](/api/v1/files/",
    "[bed plan.svg](/api/v1/files/",
    "[Plan](/api/v1/files/",
    "[Plan](/api/v1/files/",
    "[bed plan.svg](/api/v1/files/",
    "[Beds](/api/v1/files/",
  ]);
  const { differences } = await roundTrip();
  expect(
    differences.filter(({ path }) => !path.startsWith(".obsidian")),
  ).toEqual([]);
});

it("shows titles, tree, names, links, images and callouts as Zack has them", async () => {
  await run({ page: undefined });
  const docs = await zack.zack.doc.list({ limit: 500 });
  const doc = (slug: string) => docs.find((row) => row.slug === slug);
  const top = doc(page);
  expect(top?.title).toBe(`Garden ${page.split("-")[1]}`);
  expect(doc("plants")?.parentId).toBe(top?.id);
  expect(doc("tomato")?.parentId).toBe(doc("plants")?.id);
  expect(doc("2026-05-01")?.parentId).toBe(doc("2026")?.id);
  // The team's own page keeps its address.
  expect(doc("odd-fuer-agenten")?.title).toBe("fuer-agenten");
  expect(docs.some(({ slug }) => /^note-[0-9a-f]{8}$/.test(slug))).toBe(true);

  const club = await get("home");
  expect(club.title).toBe("Garden club");
  expect(club.aliases).toEqual(["start here", "club home", "garden club"]);
  expect(club.fixed).toBe(true);
  expect(club.bodyMd).toContain("Status: active - Created: 2026-03-01");
  expect(club.bodyMd).toContain("Tags: #index, #club");
  expect(club.bodyMd).not.toContain("cssclasses");
  expect(club.bodyMd).not.toContain("\n# Garden club");
  expect(club.bodyMd).toContain(
    "[Watering plan](/wiki/watering-plan) or [the tomato page](/wiki/tomato)",
  );
  expect(club.bodyMd).toContain(
    "[Watering plan > Summer](/wiki/watering-plan#Summer)",
  );
  // As `[[x]]` Zack would list it as a broken link every day.
  expect(club.bodyMd).toContain("\\[\\[Greenhouse ideas\\]\\]");
  expect(club.links).toEqual([]);

  const file = "/api/v1/files/[0-9a-f-]{36}";
  const tomato = (await get("tomato")).bodyMd;
  expect(tomato).toMatch(new RegExp(`!\\[\\]\\(${file}\\)\n`));
  expect(tomato).toMatch(new RegExp(`!\\[\\]\\(${file} "=300"\\)`));
  expect(tomato).toMatch(new RegExp(`!\\[Ripe one\\]\\(${file} "=200"\\)`));
  expect(tomato).toMatch(new RegExp(`!\\[Small\\]\\(${file} "=120"\\)`));
  expect((await get("watering-plan")).bodyMd).toContain(
    "| [red one](/wiki/tomato) |",
  );
  const spade = (await get("spade")).bodyMd;
  expect(spade).toContain("> [!note]\n> A plain one.");
  expect(spade).toContain("> [!WARNING]\n> **Sharp edge**\n>\n> Keep away");
  expect(spade).toContain("> [!NOTE]\n> **Folded, own kind**\n>\n> Nobody");
  expect(spade).toContain("> > [!CAUTION]\n> > **Inside**\n> >\n> > Deep");
  const code = (await get("code")).bodyMd;
  expect(code).toContain('echo "![[tomato.png]]"');
  expect(code).toContain("two ` ticks [[Basil]]``, then [Basil](/wiki/basil)");
  expect(code).toContain("An open ` tick and [Tomato](/wiki/tomato).");
  expect((await get("files")).bodyMd).toContain("[nobody links here.txt](");
  expect(
    (await zack.zack.doc.backlinks({ slug: "basil" })).map(({ slug }) => slug),
  ).toContain("spade");
});

it("changes nothing when the vault did not change, and asks nobody", async () => {
  await run();
  expect(await zack.zack.inbox.list({})).toEqual([]);
  expect(await database.db.select().from(schema.docSuggestion)).toEqual([]);
  expect(await database.db.select().from(schema.inboxItem)).toEqual([]);
  const events = await database.db.$count(schema.event);
  forget();
  const again = await run();
  expect(again).toMatchObject({
    created: 0,
    updated: 0,
    moved: 0,
    uploaded: 0,
  });
  expect(again.unchanged).toBe(again.notes + again.folders);
  expect(wrote()).toEqual([]);
  expect(await database.db.$count(schema.event)).toBe(events);
});

it("updates, renames, moves, archives and brings back", async () => {
  await run();
  const before = new Map(
    (await zack.zack.doc.list({ limit: 500 })).map((doc) => [doc.slug, doc]),
  );
  await put("Plants/Basil.md", `${await text("Plants/Basil.md")}\nMore.\n`);
  // Renamed, with the links in other notes following as Obsidian does it.
  await rename(join(vault, "Watering plan.md"), join(vault, "Irrigation.md"));
  await put(
    "Home.md",
    (await text("Home.md")).replaceAll("Watering plan", "Irrigation"),
  );
  // Renamed and changed.
  await rename(join(vault, "Tools/Spade.md"), join(vault, "Tools/Shovel.md"));
  await put("Tools/Shovel.md", `${await text("Tools/Shovel.md")}\nNew line.\n`);
  // A renamed folder.
  await rename(join(vault, "People"), join(vault, "Members"));
  await rm(join(vault, "Tools/Rule first.md"));
  await rm(join(vault, "Journal/2025"), { recursive: true });

  const plan = await run({ dryRun: true });
  forget();
  const report = await run();
  expect({ ...plan, dryRun: false }).toEqual(report);
  expect(report.failed).toEqual([]);
  expect(report.conflicts).toEqual([]);
  expect(report.created).toBe(0);
  expect(report.renamed).toHaveLength(6);
  expect(report.archived.sort()).toEqual([
    "Journal/2025/",
    "Journal/2025/2025-12-31.md",
    "Tools/Rule first.md",
  ]);
  const after = new Map(
    (await zack.zack.doc.list({ limit: 500, archived: true })).map((doc) => [
      doc.slug,
      doc,
    ]),
  );
  expect(after.get("watering-plan")).toMatchObject({
    id: before.get("watering-plan")?.id,
    title: "Irrigation",
  });
  expect(after.get("spade")?.title).toBe("Shovel");
  expect(after.get("people")?.title).toBe("Members");
  expect(after.get("rule-first")?.archivedAt).toBeTruthy();
  expect(after.get("code")?.updatedAt).toBe(before.get("code")?.updatedAt);
  expect((await roundTrip()).differences.map(({ path }) => path)).toEqual([
    ".obsidian",
    ".obsidian/app.json",
  ]);

  await put("Tools/Rule first.md", "Back again.\n");
  const third = await run();
  expect(third).toMatchObject({ created: 0, restored: 1, conflicts: [] });
  expect(await get("rule-first")).toMatchObject({ archivedAt: null });
  expect((await get("rule-first")).bodyMd).toContain("Back again.");
  forget();
  await run();
  expect(wrote()).toEqual([]);
});

it("moves a note to another folder with its page", async () => {
  await run();
  await rename(join(vault, "Plants/Basil.md"), join(vault, "Tools/Basil.md"));
  const report = await run();
  expect(report).toMatchObject({ created: 0, moved: 1, archived: [] });
  const docs = await zack.zack.doc.list({ limit: 500 });
  expect(docs.find(({ slug }) => slug === "basil")?.parentId).toBe(
    docs.find(({ slug }) => slug === "tools")?.id,
  );
});

it("never overwrites what someone changed in Zack", async () => {
  await run();
  const change = async (slug: string) => {
    const { bodyMd } = await get(slug);
    await zack.zack.doc.update({
      slug,
      bodyMd: `${bodyMd}\nWritten in Zack.\n`,
    });
  };
  await change("basil");
  await change("spade");
  await zack.zack.doc.archive({ slug: "code" });
  await put("Plants/Basil.md", "Written in Obsidian.\n");
  await rm(join(vault, "Tools/Spade.md"));
  await put("Plants/Tomato.md", "Only here.\n");
  const expected = [
    { path: "Plants/Basil.md", slug: "basil", why: "changed in Zack" },
    { path: "Tools/Code.md", slug: "code", why: "archived in Zack" },
    {
      path: "Tools/Spade.md",
      slug: "spade",
      why: "deleted in Obsidian, changed in Zack",
    },
  ];
  const sorted = (report: Awaited<ReturnType<typeof run>>) =>
    report.conflicts.sort((a, b) => a.path.localeCompare(b.path));
  const report = await run();
  expect(sorted(report)).toEqual(expected);
  // The note, and the folder that now lists a file nothing links to.
  expect(report.updated).toBe(2);
  expect((await get("basil")).bodyMd).toContain("Written in Zack.");
  expect((await get("spade")).archivedAt).toBeNull();
  expect((await get("tomato")).bodyMd).toContain("Only here.");
  // Still there next time, also after a refresh that finished.
  forget();
  expect(sorted(await run())).toEqual(expected);
  expect(wrote()).toEqual([]);

  // The export brings Zack's version back as Obsidian text.
  const { out, report: back } = await roundTrip();
  expect(back.changed.sort()).toEqual(["Plants/Basil.md", "Tools/Spade.md"]);
  expect(back.leftOut).toEqual(["Tools/Code.md"]);
  expect(await readFile(join(out, "Plants/Basil.md"), "utf8")).toBe(
    `${sampleVault["Plants/Basil.md"]}\nWritten in Zack.\n`,
  );
  expect(await readFile(join(out, "Tools/Spade.md"), "utf8")).toBe(
    `${sampleVault["Tools/Spade.md"]}\nWritten in Zack.\n`,
  );

  // Taking Zack's text over into the vault settles it.
  await put(
    "Plants/Basil.md",
    await readFile(join(out, "Plants/Basil.md"), "utf8"),
  );
  expect(sorted(await run()).map(({ path }) => path)).toEqual([
    "Tools/Code.md",
    "Tools/Spade.md",
  ]);
  const forced = await run({ overwrite: ["Tools/Code.md", "Tools/Spade.md"] });
  expect(forced.conflicts).toEqual([]);
  expect((await get("code")).archivedAt).toBeNull();
  expect((await get("spade")).archivedAt).toBeTruthy();
});
