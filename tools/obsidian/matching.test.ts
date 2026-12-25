import { rename, rm } from "node:fs/promises";
import { join } from "node:path";
import { expect, it } from "vitest";
import { writeVault } from "./sample.ts";
import {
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

it("does not archive a note with live pages below it", async () => {
  await run();
  const { doc } = zack.zack;
  await doc.create({ slug: "sub", title: "Sub", parent: "basil", bodyMd: "S" });
  await rm(join(vault, "Plants/Basil.md"));
  for (const overwrite of [[], ["all"]]) {
    const report = await run({ overwrite });
    expect(report.archived).toEqual([]);
    expect(report.conflicts).toEqual([
      {
        path: "Plants/Basil.md",
        slug: "basil",
        why: "deleted in Obsidian, has pages below it in Zack",
      },
    ]);
  }
  expect((await get("basil")).archivedAt).toBeNull();
  await doc.archive({ slug: "sub" });
  expect((await run()).archived).toEqual(["Plants/Basil.md"]);
});

it("takes two notes from one template for two notes", async () => {
  const note = (what: string) =>
    `---\ntype: meeting\nstatus: open\ntags: [club, meeting]\nroom: shed\n---\n# Meeting\n\n## Present\n\n## Topics\n\n${what}\n\n## Decisions\n\n## Next\n`;
  await put("Meeting one.md", note("The fence is broken."));
  await put("Tools/List.md", note("Two rakes and a barrow."));
  await put("Blank.md", note(""));
  await run();
  await rm(join(vault, "Meeting one.md"));
  await rm(join(vault, "Tools/List.md"));
  await rm(join(vault, "Blank.md"));
  await put("Meeting two.md", note("Who waters in August?"));
  await put("Plants/List.md", note("Beans, peas, kale."));
  await put("Fresh.md", note(""));
  const report = await run();
  expect(report.renamed).toEqual([]);
  expect(report).toMatchObject({ created: 3, failed: [] });
  expect(report.archived.sort()).toEqual([
    "Blank.md",
    "Meeting one.md",
    "Tools/List.md",
  ]);
  // Moved and changed a little, it is the same note.
  await rm(join(vault, "Plants/List.md"));
  await put("List.md", note("Beans, peas, kale.\n\nLeek."));
  expect((await run()).renamed).toEqual([
    { from: "Plants/List.md", to: "List.md" },
  ]);
});

it("finds a page by its old address", async () => {
  await run();
  const { doc } = zack.zack;
  await doc.update({ slug: "basil", newSlug: "herb" });
  await doc.update({ slug: "tools", newSlug: "shed" });
  await doc.update({ slug: page, newSlug: `${page}-new` });
  const { report: back, differences } = await roundTrip();
  expect(differences.map(({ path }) => path)).toEqual(settings);
  expect(back).toMatchObject({ added: [], leftOut: [], changed: [] });

  await put("Plants/Basil.md", "New text.\n");
  const report = await run();
  expect(report).toMatchObject({
    page: `${page}-new`,
    created: 0,
    conflicts: [],
    failed: [],
    archived: [],
  });
  const herb = await get("herb");
  expect(herb.bodyMd).toContain("New text.");
  expect(herb.aliases).toContain("basil");
  expect((await get("spade")).bodyMd).toContain("(/wiki/herb)");
  forget();
  await run();
  expect(wrote()).toEqual([]);
  expect((await roundTrip()).differences.map(({ path }) => path)).toEqual(
    settings,
  );
});

it("leaves a page alone that only has the same name as a deleted one", async () => {
  await run();
  await zack.zack.doc.create({
    slug: "cooking",
    title: "Cooking",
    aliases: ["gone-note"],
    bodyMd: "Ours.",
  });
  await put("Gone note.md", "Text.\n");
  const stuck = remoteOf(
    owner,
    (call, input) =>
      call === "doc.create" && (input as { slug: string }).slug === "gone-note",
  );
  expect((await run({ remote: stuck })).failed).toHaveLength(1);
  expect(await run()).toMatchObject({ created: 1, conflicts: [] });
  expect((await get("cooking")).bodyMd).toBe("Ours.");
});

it("carries folders and words named like parts of JavaScript", async () => {
  await writeVault(vault, {
    "__proto__/One.md": "> [!constructor] Odd kind\n> Text\n",
    "__proto__/x.constructor": "file",
    "constructor/toString.md": "---\nconstructor: a\n__proto__: [b]\n---\nT\n",
    "Plain.md": "[[One]] and [[toString]]\n",
  });
  expect((await run()).failed).toEqual([]);
  expect((await get("one")).bodyMd).toContain("> [!NOTE]\n> **Odd kind**");
  forget();
  expect(await run()).toMatchObject({ created: 0, conflicts: [] });
  expect(wrote()).toEqual([]);
  await rename(join(vault, "Plain.md"), join(vault, "__proto__/Plain.md"));
  expect((await run()).moved).toBe(1);
  expect((await roundTrip()).differences.map(({ path }) => path)).toEqual(
    settings,
  );
});
