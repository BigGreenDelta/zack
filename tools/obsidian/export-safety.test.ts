import { mkdir, readdir, readFile, rm, symlink } from "node:fs/promises";
import { join } from "node:path";
import { gunzipSync, gzipSync } from "node:zlib";
import { expect, it } from "vitest";
import { exportVault } from "./export.ts";
import type { State } from "./state.ts";
import {
  get,
  home,
  page,
  roundTrip,
  run,
  stateIds,
  text,
  zack,
} from "./testing.ts";

/** Changes the packed file the way someone with access to the page could. */
async function craft(change: (state: State) => void) {
  const { bodyMd } = await get(page);
  const [id] = stateIds(bodyMd);
  const state = JSON.parse(
    gunzipSync((await zack.download(id)).data).toString(),
  );
  change(state);
  const now = await zack.upload(
    "state.gz",
    "application/gzip",
    gzipSync(JSON.stringify(state)),
  );
  await zack.zack.doc.update({ slug: page, bodyMd: bodyMd.replace(id, now) });
}

it("writes nothing outside the target folder", async () => {
  await run();
  await craft((state) => {
    const [file] = Object.values(state.files);
    state.files["../outside.txt"] = file;
    state.files["Files/../../outside too.txt"] = file;
    state.files["/../../outside three.txt"] = file;
    // A folder named `..`, and what is in it.
    state.folders[".."] = state.folders.Plants;
    delete state.folders.Plants;
    state.notes["../Basil.md"] = state.notes["Plants/Basil.md"];
    delete state.notes["Plants/Basil.md"];
  });
  const around = join(home, `around ${page}`);
  await mkdir(join(around, "x"), { recursive: true });
  const out = join(around, "x/out");
  const report = await exportVault(zack, page, out, 1);
  expect(report.failed.map(({ path }) => path).sort()).toEqual(
    expect.arrayContaining(["../outside.txt", "Files/../../outside too.txt"]),
  );
  expect(await readdir(around)).toEqual(["x"]);
  expect(await readdir(join(around, "x"))).toEqual(["out"]);
});

it("does not follow a link that leads out of the target folder", async () => {
  await run();
  const out = join(home, `linked ${page}`);
  const elsewhere = join(home, `elsewhere ${page}`);
  await mkdir(elsewhere);
  let planted: Promise<void> | undefined;
  const remote = {
    ...zack,
    async download(id: string) {
      const file = await zack.download(id);
      // Someone puts a link there while the export runs.
      if (file.name !== "obsidian-import-state.json.gz") {
        planted ??= rm(join(out, "Files"), {
          recursive: true,
          force: true,
        }).then(() => symlink(elsewhere, join(out, "Files")));
        await planted;
      }
      return file;
    },
  };
  const report = await exportVault(remote, page, out, 1);
  expect(report.failed.length).toBeGreaterThan(0);
  expect(await readdir(elsewhere)).toEqual([]);
});

it("exports live pages below an archived page and names what it cannot reach", async () => {
  await run();
  const { doc } = zack.zack;
  await doc.create({ slug: "sub", title: "Sub", parent: "basil", bodyMd: "S" });
  await doc.archive({ slug: "basil" });
  await doc.archive({ slug: "tools" });
  await doc.create({ slug: "away", title: "Away", bodyMd: "Elsewhere" });
  await doc.move({ slug: "tomato", parent: "away" });
  const { out, report } = await roundTrip();
  expect(report.added).toEqual(["Plants/Basil/Sub.md"]);
  expect(await readFile(join(out, "Plants/Basil/Sub.md"), "utf8")).toBe("S");
  expect(await readFile(join(out, "Tools/Spade.md"), "utf8")).toBe(
    await text("Tools/Spade.md"),
  );
  expect(report.leftOut).toEqual(["Plants/Basil.md"]);
  expect(report.unreached).toEqual(["Plants/Tomato.md"]);
});

it("shortens file names by their bytes", async () => {
  await run();
  const title = "界".repeat(100);
  for (const slug of ["long-a", "long-b"])
    await zack.zack.doc.create({ slug, title, parent: "tools", bodyMd: slug });
  await zack.zack.doc.create({
    slug: "emoji",
    title: "🌱".repeat(100),
    parent: "tools",
    bodyMd: "e",
  });
  const { out, report } = await roundTrip();
  expect(report.failed).toEqual([]);
  expect(report.added).toHaveLength(3);
  for (const path of report.added) {
    expect(Buffer.byteLength(path.split("/")[1])).toBeLessThanOrEqual(255);
    expect(path).not.toMatch(/\p{Cs}/u);
    expect(await readFile(join(out, path), "utf8")).toMatch(/long-|e/);
  }
});
