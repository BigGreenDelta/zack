import { mkdir, rename } from "node:fs/promises";
import { join } from "node:path";
import { expect, it } from "vitest";
import { forget, get, page, put, run, vault, wrote, zack } from "./testing.ts";

const rows = () => zack.zack.doc.list({ archived: true, limit: 500 });
/** The imported tree: its pages, and the projects they are in. */
async function tree() {
  const all = await rows();
  const top = all.find(({ slug }) => slug === page);
  const ids = new Set([top?.id]);
  // Parents can come after their pages in the list.
  for (let size = 0; size < ids.size; ) {
    size = ids.size;
    for (const row of all)
      if (row.parentId && ids.has(row.parentId)) ids.add(row.id);
  }
  const below = all.filter(({ id }) => ids.has(id));
  return {
    slugs: below.map(({ slug }) => slug).sort(),
    projects: [...new Set(below.map(({ project }) => project))],
    total: all.length,
  };
}

it("leaves a tree where somebody moved it, although --project names the old place", async () => {
  for (const name of ["club", "home"])
    await zack.zack.project.create({ slug: name, name });
  await zack.zack.doc.create({
    slug: "shelf",
    title: "Shelf",
    project: "home",
  });
  await put("Beds.md", "One bed.\n");
  await run({ project: "club" });
  const first = await tree();
  expect(first.projects).toEqual(["club"]);
  expect(first.slugs.length).toBeGreaterThan(30);

  for (const place of [
    { project: "home" },
    { parent: "shelf" },
    { project: null, parent: null },
  ]) {
    const moved = await zack.zack.doc.move({ slug: page, ...place });
    const project = "project" in place ? place.project : "home";
    expect(moved).toMatchObject({ project });

    // Changed, new, renamed and moved notes, as on any other day.
    const name = `New ${moved.project}-${moved.parentId ? "below" : "top"}`;
    await put(`${name}.md`, `Only in ${name}.\n`);
    await put("Beds.md", `Beds of ${name}.\n`);
    await mkdir(join(vault, name));
    await rename(join(vault, `${name}.md`), join(vault, name, `${name}.md`));
    const before = await tree();
    const report = await run({ project: "club" });
    expect(report).toMatchObject({
      created: 2,
      updated: 1,
      archived: [],
      conflicts: [],
      failed: [],
    });
    const after = await tree();
    expect(after.projects).toEqual([project]);
    expect(after.total).toBe(before.total + 2);
    expect(after.slugs).toEqual(expect.arrayContaining(before.slugs));
    expect((await get(page)).parentId).toBe(moved.parentId);
    expect((await get("beds")).bodyMd).toContain(`Beds of ${name}.`);

    // A note that goes to another folder stays in the project, too.
    await rename(join(vault, name, `${name}.md`), join(vault, `${name}.md`));
    expect(await run({ project: "club" })).toMatchObject({
      moved: 1,
      created: 0,
      failed: [],
    });
    expect((await tree()).projects).toEqual([project]);

    forget();
    await run({ project: "club" });
    expect(wrote()).toEqual([]);
  }
}, 60_000);
