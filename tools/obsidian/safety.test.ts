import { mkdir, rm } from "node:fs/promises";
import { join } from "node:path";
import { expect, it, vi } from "vitest";
import { reportNumbers } from "./report.ts";
import { writeVault } from "./sample.ts";
import {
  forget,
  get,
  home,
  owner,
  page,
  put,
  remoteOf,
  roundTrip,
  run,
  stateIds,
  vault,
  wrote,
  zack,
} from "./testing.ts";

const settings = [".obsidian", ".obsidian/app.json"];
const busy = "another refresh is running";
/** Runs something once, just before the first call the test names. */
function interrupted(
  when: (call: string, input: unknown) => boolean,
  work: () => Promise<unknown>,
) {
  let done = false;
  return remoteOf(owner, async (call, input) => {
    if (done || !when(call, input)) return;
    done = true;
    await work();
  });
}
const savesState = (call: string, input: unknown) =>
  call === "upload" && String(input).startsWith("obsidian-import-state");

vi.setConfig({ testTimeout: 60_000 });

it("stops before an empty or wrong folder archives the import", async () => {
  await run();
  const empty = join(home, `empty ${page}`);
  await mkdir(empty);
  forget();
  await expect(run({ folder: empty })).rejects.toThrow("no notes");
  const wrong = join(home, `wrong ${page}`);
  await writeVault(wrong, { "Other.md": "Something else.\n", "new.bin": "x" });
  await expect(run({ folder: wrong })).rejects.toThrow("--allow-archive");
  // Not even a file was uploaded.
  expect(wrote()).toEqual([]);
  for (const folder of [empty, wrong]) {
    const plan = await run({ folder, dryRun: true });
    expect(plan.archived.length).toBeGreaterThan(30);
    expect(reportNumbers(plan)).toContain("--allow-archive");
  }
  expect(await run({ folder: wrong, allowArchive: true })).toMatchObject({
    failed: [],
    created: 1,
  });
  expect((await get("basil")).archivedAt).toBeTruthy();
});

it("archives a few deleted notes without asking", async () => {
  await run();
  await rm(join(vault, "Odd"), { recursive: true });
  const report = await run();
  expect(report.archived.length).toBeGreaterThan(6);
});

it("stops when another refresh saved its state meanwhile", async () => {
  await run();
  await put("Plants/Basil.md", "From the first.\n");
  const slow = interrupted(savesState, async () => {
    await run();
  });
  await expect(run({ remote: slow })).rejects.toThrow(busy);
  forget();
  expect(await run()).toMatchObject({ conflicts: [], updated: 0 });
  expect(wrote()).toEqual([]);

  // The other one starts while the first is writing its pages.
  await put("Plants/Basil.md", "Again.\n");
  const late = interrupted(
    (call, input) =>
      call === "doc.update" && (input as { slug: string }).slug === "basil",
    async () => {
      await run();
    },
  );
  await expect(run({ remote: late })).rejects.toThrow(busy);
  await run();
  expect((await get("basil")).bodyMd).toContain("Again.");
  expect((await roundTrip()).differences.map(({ path }) => path)).toEqual(
    settings,
  );
});

it("lets one of two first imports win", async () => {
  // Before the state is saved, and between looking for the page and making it.
  await expect(
    run({ remote: interrupted(savesState, () => run()) }),
  ).rejects.toThrow(busy);
  const other = `${page}-b`;
  await expect(
    run({
      page: other,
      remote: interrupted(
        (call, input) =>
          call === "doc.create" && (input as { slug: string }).slug === other,
        () => run({ page: other }),
      ),
    }),
  ).rejects.toThrow(busy);
  for (const slug of [page, other]) {
    forget();
    expect(await run({ page: slug })).toMatchObject({
      conflicts: [],
      created: 0,
    });
    expect(wrote()).toEqual([]);
  }
  expect((await roundTrip()).differences.map(({ path }) => path)).toEqual(
    settings,
  );
});

it("keeps the state before for one more round", async () => {
  await run();
  const first = stateIds((await get(page)).bodyMd);
  await put("Plants/Basil.md", "Two.\n");
  await run();
  const second = stateIds((await get(page)).bodyMd);
  expect(second).not.toEqual(first);
  const versions = await zack.zack.doc.history({ slug: page });
  for (const { id } of versions) {
    await zack.zack.doc.restore({ slug: page, version: id });
    await expect(run({ dryRun: true })).resolves.toMatchObject({ failed: [] });
  }
  await zack.zack.doc.restore({ slug: page, version: versions[0].id });
  await put("Plants/Basil.md", "Three.\n");
  await run();
  await expect(zack.download(first[0])).rejects.toThrow();
  await zack.download(second[0]);
});

it("keeps the state before also after a refresh that stopped", async () => {
  await run();
  const first = stateIds((await get(page)).bodyMd);
  await put("Plants/Basil.md", "Two.\n");
  const stuck = remoteOf(
    owner,
    (call, input) =>
      call === "doc.update" && (input as { slug: string }).slug === "basil",
  );
  expect((await run({ remote: stuck })).failed).toHaveLength(1);
  await zack.download(first[0]);
  expect((await run()).failed).toEqual([]);
  await zack.download(first[0]);
});
