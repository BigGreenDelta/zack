import { readFile } from "node:fs/promises";
import { basename, join, posix } from "node:path";
import { baseName, convertNote, type Links, restorePage } from "./markdown.ts";
import {
  allRows,
  type Entry,
  emptyState,
  type FileEntry,
  folderBody,
  type Page,
  pageHash,
  type Row,
  readPage,
  readTop,
  type State,
  saveState,
  topBody,
} from "./state.ts";
import {
  byName,
  folderOf,
  freeSlug,
  isImage,
  linkIndex,
  linkNames,
  type Note,
  readVault,
  type Vault,
} from "./vault.ts";
import { each, errorCode, type Remote } from "./zack.ts";

export type ImportOptions = {
  folder: string;
  remote?: Remote;
  /** Address of the import's top page. */
  page?: string;
  project?: string;
  parent?: string;
  dryRun?: boolean;
  /** Notes whose page is replaced although someone changed it in Zack. */
  overwrite?: string[];
  parallel?: number;
};
export type Conflict = { path: string; slug: string; why: string };
export type Report = {
  page: string;
  dryRun: boolean;
  notes: number;
  folders: number;
  files: number;
  bytes: number;
  created: number;
  updated: number;
  moved: number;
  renamed: { from: string; to: string }[];
  archived: string[];
  restored: number;
  unchanged: number;
  uploaded: number;
  conflicts: Conflict[];
  failed: { path: string; error: string }[];
  unresolved: { note: string; target: string }[];
  ambiguous: { note: string; target: string; chosen: string }[];
  resolvedByTitle: number;
  tooLarge: { path: string; size: number }[];
  duplicates: { name: string; paths: string[] }[];
  notText: string[];
  skipped: string[];
  /** Notes whose steps cannot be undone one by one: kept whole. */
  keptWhole: string[];
  callouts: number;
  /** Links to a heading or block, which open the page at its top. */
  headingLinks: number;
  /** Notes with `%% comments %%`, which Zack shows. */
  comments: string[];
  aliasesLeftOut: { note: string; alias: string }[];
};

const reviewDays = 730;
const similar = 0.5;
const mimes: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  svg: "image/svg+xml",
  webp: "image/webp",
  avif: "image/avif",
  pdf: "application/pdf",
  mp3: "audio/mpeg",
  m4a: "audio/mp4",
  wav: "audio/wav",
  mp4: "video/mp4",
  canvas: "application/json",
  json: "application/json",
};
const mime = (path: string) =>
  mimes[posix.extname(path).slice(1).toLowerCase()] ??
  "application/octet-stream";

const lines = (text: string) =>
  new Set(
    text
      .split("\n")
      .map((line) => line.trim())
      .filter((line) => line.length > 2),
  );
function likeness(a: Set<string>, b: Set<string>) {
  let shared = 0;
  for (const line of a) if (b.has(line)) shared++;
  return shared / Math.max(a.size, b.size, 1);
}

/** Pairs notes with the pages they had, also after a rename. */
async function matchNotes(vault: Vault, state: State, remote?: Remote) {
  const pairs = new Map<string, string>();
  const missing = new Set(Object.keys(state.notes));
  const fresh = new Map(vault.notes);
  const pair = (now: string, before: string) => {
    pairs.set(now, before);
    missing.delete(before);
    fresh.delete(now);
  };
  for (const path of vault.notes.keys())
    if (Object.hasOwn(state.notes, path)) pair(path, path);
  const old = (test: (path: string) => boolean) => [...missing].filter(test);
  for (const note of [...fresh.values()]) {
    if (!note.text.trim()) continue;
    const same = old((path) => state.notes[path].sha === note.sha);
    const best =
      same.find((path) => baseName(path) === baseName(note.path)) ?? same[0];
    if (best) pair(note.path, best);
  }
  const freshNames = byName(fresh.keys());
  const oldNames = byName(missing);
  for (const [name, now] of freshNames) {
    const before = oldNames.get(name);
    if (now.length === 1 && before?.length === 1) pair(now[0], before[0]);
  }
  if (!remote || !missing.size || !fresh.size) return { pairs, missing };
  const names = linkNames(state.notes, state.files);
  const texts = new Map<string, Set<string>>();
  await each([...missing], 6, async (path) => {
    const entry = state.notes[path];
    const doc = await readPage(remote, entry.slug);
    if (doc) texts.set(path, lines(restorePage(doc.bodyMd, entry.kept, names)));
  });
  const scores = [...fresh.values()].flatMap((note) => {
    const text = lines(note.text);
    return [...texts].map(([before, other]) => ({
      now: note.path,
      before,
      score: likeness(text, other),
    }));
  });
  for (const { now, before, score } of scores.sort((a, b) => b.score - a.score))
    if (score >= similar && fresh.has(now) && missing.has(before))
      pair(now, before);
  return { pairs, missing };
}

/** A folder that is gone lends its page to the one most of its notes went to. */
function matchFolders(vault: Vault, state: State, pairs: Map<string, string>) {
  const now = new Set(vault.folders);
  const moves = new Map<string, Map<string, number>>();
  for (const [path, before] of pairs) {
    // Compare level by level from the end: `a/b/x.md` to `c/b/x.md`.
    let [to, from] = [folderOf(path), folderOf(before)];
    while (to !== from && to && from) {
      if (!now.has(from) && !Object.hasOwn(state.folders, to)) {
        const counts = moves.get(from) ?? new Map<string, number>();
        counts.set(to, (counts.get(to) ?? 0) + 1);
        moves.set(from, counts);
      }
      if (posix.basename(to) !== posix.basename(from)) break;
      [to, from] = [folderOf(to), folderOf(from)];
    }
  }
  const result = new Map<string, string>();
  for (const path of vault.folders)
    if (Object.hasOwn(state.folders, path)) result.set(path, path);
  for (const [from, counts] of moves) {
    const [to] = [...counts].sort((a, b) => b[1] - a[1])[0];
    if (Object.hasOwn(state.folders, from) && !result.has(to))
      result.set(to, from);
  }
  return result;
}

function pageAliases(
  note: Note,
  slug: string,
  names: Map<string, string[]>,
  titles: Map<string, string[]>,
) {
  const lower = (text: string) => text.trim().toLowerCase();
  const wanted = [
    ...note.aliases,
    // Zack finds `[[Title]]` by address or alias, not by title.
    ...(titles.get(lower(note.title))?.length === 1 ? [note.title] : []),
    ...(names.get(lower(baseName(note.path)))?.length === 1
      ? [baseName(note.path)]
      : []),
  ];
  const all = [...new Set(wanted.map(lower))].filter(
    (alias) => alias && alias !== slug,
  );
  const fits = all.filter((alias) => alias.length <= 80).slice(0, 20);
  return { fits, leftOut: all.filter((alias) => !fits.includes(alias)) };
}

type Item = {
  path: string;
  page: Page;
  sort: number;
  parent: string;
  old?: { hash: string; was?: string; edited?: boolean };
  moved: boolean;
  returned: boolean;
};

export async function importVault(options: ImportOptions): Promise<Report> {
  const { remote, dryRun = false, parallel = 8 } = options;
  if (!remote && !dryRun) throw new Error("An import needs a Zack server.");
  const vault = await readVault(options.folder);
  const top = {
    slug:
      options.page ??
      freeSlug(basename(options.folder), options.folder, new Set()),
    title: basename(options.folder),
  };
  if (remote) {
    const me = await remote.zack.me({});
    if (me.kind !== "human")
      throw new Error(
        "Use a personal token. An agent's pages are drafts and its changes suggestions someone has to accept.",
      );
  }
  const rows = remote ? await allRows(remote) : new Map<string, Row>();
  const before = remote ? await readTop(remote, top.slug) : undefined;
  if (rows.get(top.slug)?.archivedAt)
    throw new Error(`The page "${top.slug}" is archived. Restore it first.`);
  const state = before?.state ?? emptyState();
  const next = emptyState();

  const report: Report = {
    page: top.slug,
    dryRun,
    notes: vault.notes.size,
    folders: vault.folders.length,
    files: vault.files.size,
    bytes: 0,
    created: 0,
    updated: 0,
    moved: 0,
    renamed: [],
    archived: [],
    restored: 0,
    unchanged: 0,
    uploaded: 0,
    conflicts: [],
    failed: [],
    unresolved: [],
    ambiguous: [],
    resolvedByTitle: 0,
    tooLarge: vault.tooLarge,
    duplicates: [...byName(vault.notes.keys())]
      .filter(([, paths]) => paths.length > 1)
      .map(([name, paths]) => ({ name, paths })),
    notText: vault.notText,
    skipped: vault.skipped,
    keptWhole: [],
    callouts: 0,
    headingLinks: 0,
    comments: [],
    aliasesLeftOut: [],
  };

  // 1. Which page belongs to which note and folder.
  const { pairs, missing } = await matchNotes(vault, state, remote);
  const folders = matchFolders(vault, state, pairs);
  const taken = new Set([
    top.slug,
    ...rows.keys(),
    ...[state.notes, state.folders, state.gone].flatMap((entries) =>
      Object.values(entries).map(({ slug }) => slug),
    ),
  ]);
  const slugs = new Map<string, string>([["", top.slug]]);
  for (const path of vault.folders) {
    const from = folders.get(path);
    slugs.set(
      path,
      from === undefined
        ? freeSlug(posix.basename(path), path, taken)
        : state.folders[from].slug,
    );
  }
  const oldEntry = (path: string) => {
    const from = pairs.get(path);
    return from !== undefined
      ? state.notes[from]
      : Object.hasOwn(state.gone, path)
        ? state.gone[path]
        : undefined;
  };
  for (const path of vault.notes.keys()) {
    const from = pairs.get(path);
    if (from !== undefined && from !== path)
      report.renamed.push({ from, to: path });
    slugs.set(
      path,
      oldEntry(path)?.slug ?? freeSlug(baseName(path), path, taken),
    );
  }

  // 2. Files: the same bytes keep their id, also under another name.
  const spare = new Map<string, FileEntry[]>();
  for (const [path, file] of Object.entries(state.files))
    if (vault.files.get(path)?.sha !== file.sha)
      spare.set(file.sha, [...(spare.get(file.sha) ?? []), file]);
  const uploads: string[] = [];
  for (const [path, { sha, size, mtime }] of vault.files) {
    report.bytes += size;
    const own = Object.hasOwn(state.files, path)
      ? state.files[path]
      : undefined;
    const kept = own?.sha === sha ? own : spare.get(sha)?.pop();
    if (!kept) uploads.push(path);
    next.files[path] = {
      id: kept?.id ?? `new-${uploads.length}`,
      sha,
      size,
      mtime,
    };
  }
  report.uploaded = uploads.length;
  if (remote && !dryRun)
    await each(uploads, 4, async (path) => {
      next.files[path].id = await remote.upload(
        posix.basename(path),
        mime(path),
        await readFile(join(vault.root, path)),
      );
    });

  // 3. The pages.
  const find = linkIndex([...vault.notes.values()], vault.files.keys());
  const notePages = Object.fromEntries(
    [...vault.notes.keys()].map((path) => [
      path,
      { slug: slugs.get(path) as string },
    ]),
  );
  const names = linkNames(notePages, next.files);
  const used = new Set<string>();
  const noteNames = byName(vault.notes.keys());
  const titles = byName(
    vault.notes.keys(),
    (path) => vault.notes.get(path)?.title ?? "",
  );
  const items: Item[] = [];
  const parentOf = (path: string) => slugs.get(folderOf(path)) ?? top.slug;
  const oldParent = (path: string) =>
    folderOf(path) ? state.folders[folderOf(path)]?.slug : top.slug;
  for (const [path, note] of vault.notes) {
    report.bytes += Buffer.byteLength(note.text);
    const slug = notePages[path].slug;
    const links: Links = {
      ...names,
      resolve(target) {
        const found = find(target, path);
        if (!found) return undefined;
        if (found.bySpoken) report.resolvedByTitle++;
        if (found.ambiguous)
          report.ambiguous.push({ note: path, target, chosen: found.path });
        const file = next.files[found.path];
        if (file) {
          used.add(found.path);
          return { kind: "file", id: file.id, image: isImage(found.path) };
        }
        return { kind: "note", slug: notePages[found.path].slug };
      },
    };
    const result = convertNote(note.text, note.title, path, slug, links);
    if (result.kept.full !== undefined) report.keptWhole.push(path);
    report.callouts += result.callouts;
    report.headingLinks += result.places;
    if (/%%[\s\S]*?%%/.test(note.text)) report.comments.push(path);
    for (const target of result.unresolved)
      report.unresolved.push({ note: path, target });
    const aliases = pageAliases(note, slug, noteNames, titles);
    for (const alias of aliases.leftOut)
      report.aliasesLeftOut.push({ note: path, alias });
    const page = {
      slug,
      title: note.title,
      body: result.page,
      aliases: aliases.fits,
    };
    next.notes[path] = {
      slug,
      hash: pageHash(page),
      sha: note.sha,
      mtime: note.mtime,
      title: note.title,
      aliases: aliases.fits,
      kept: result.kept,
    };
    const from = pairs.get(path);
    items.push({
      path,
      page,
      sort: 10,
      parent: parentOf(path),
      old: oldEntry(path),
      moved: from !== undefined && oldParent(from) !== parentOf(path),
      returned: from === undefined && oldEntry(path) !== undefined,
    });
  }
  const loose = (folder: string) =>
    [...vault.files.keys()].filter(
      (path) => folderOf(path) === folder && !used.has(path),
    );
  const folderItems = vault.folders.map((path): Item => {
    const page = {
      slug: slugs.get(path) as string,
      title: posix.basename(path).trim() || "Untitled",
      body: folderBody(path, loose(path), next),
      aliases: [],
    };
    next.folders[path] = { slug: page.slug, hash: pageHash(page) };
    const from = folders.get(path);
    return {
      path: `${path}/`,
      page,
      sort: 0,
      parent: parentOf(path),
      old: from === undefined ? undefined : state.folders[from],
      moved: from !== undefined && oldParent(from) !== parentOf(path),
      returned: false,
    };
  });

  // 4. What has to happen, and what someone changed in Zack meanwhile.
  const force = new Set(options.overwrite);
  const finished = before?.finished && Date.parse(before.finished);
  type Job = Item & {
    work: Set<"create" | "restore" | "update" | "move" | "protect">;
    at?: string;
  };
  const jobs = new Map<string, Job>();
  const conflict = (item: Item, why: string) => {
    report.conflicts.push({ path: item.path, slug: item.page.slug, why });
    // The old entry stays, so the conflict is found again next time.
    const entries = item.path.endsWith("/") ? next.folders : next.notes;
    const path = item.path.replace(/\/$/, "");
    if (item.old) entries[path] = { ...(item.old as Entry), edited: true };
  };
  // The hash before counts only while the last refresh is half done.
  const known = (old: { hash: string; was?: string }) =>
    finished ? [old.hash] : [old.hash, old.was];
  const check = async (item: Item) => {
    const { slug } = item.page;
    const row = rows.get(slug);
    const work: Job["work"] = new Set();
    let at: string | undefined;
    let was = item.old?.hash;
    const forced = force.has(item.path) || force.has("all");
    const hash = pageHash(item.page);
    if (!item.old || (!row && (!finished || forced))) work.add("create");
    else if (!row) return conflict(item, "deleted in Zack");
    else {
      if (row.archivedAt) {
        if (!item.returned && finished && !forced)
          return conflict(item, "archived in Zack");
        work.add("restore");
      }
      const changed = hash !== item.old.hash;
      if (
        changed ||
        item.old.edited ||
        !finished ||
        Date.parse(row.updatedAt) > finished
      ) {
        const doc = remote && (await readPage(remote, slug));
        if (!doc) return conflict(item, "deleted in Zack");
        const current = pageHash({
          title: doc.title,
          body: doc.bodyMd,
          aliases: doc.aliases,
        });
        if (current !== hash) {
          if (!known(item.old).includes(current) && !forced)
            return conflict(item, "changed in Zack");
          work.add("update");
          at = doc.updatedAt;
          was = current;
        }
      }
      if (item.moved) work.add("move");
      if (!finished && row.verifyEveryDays !== reviewDays) work.add("protect");
    }
    if (work.size) jobs.set(item.path, { ...item, work, at });
    else report.unchanged++;
    if (was && was !== hash) {
      const entry = item.path.endsWith("/")
        ? next.folders[item.path.slice(0, -1)]
        : next.notes[item.path];
      entry.was = was;
    }
  };
  await each([...folderItems, ...items], parallel, check);

  // Notes that are gone: their pages are archived, never deleted.
  const archive: { path: string; slug: string }[] = [];
  for (const [path, entry] of Object.entries(state.gone))
    if (!Object.hasOwn(next.notes, path)) next.gone[path] = entry;
  const retire = async (
    path: string,
    entry: { slug: string; hash: string; was?: string },
  ) => {
    const row = rows.get(entry.slug);
    if (!row || row.archivedAt) return true;
    const doc = remote && (await readPage(remote, entry.slug));
    const current =
      doc &&
      pageHash({ title: doc.title, body: doc.bodyMd, aliases: doc.aliases });
    if (
      !(current && known(entry).includes(current)) &&
      !force.has(path) &&
      !force.has("all")
    ) {
      report.conflicts.push({
        path,
        slug: entry.slug,
        why: "deleted in Obsidian, changed in Zack",
      });
      return false;
    }
    archive.push({ path, slug: entry.slug });
    return true;
  };
  for (const path of missing) {
    const entry = state.notes[path];
    if (await retire(path, entry)) next.gone[path] = entry;
    else next.notes[path] = { ...entry, edited: true };
  }
  const keptFolders = new Set(folders.values());
  const leaving = new Set(
    archive.map(({ slug }) => rows.get(slug)?.id ?? slug),
  );
  // Deepest first, so a folder is empty once its subfolders have gone.
  const goneFolders = Object.keys(state.folders)
    .filter((path) => !keptFolders.has(path))
    .sort((a, b) => b.split("/").length - a.split("/").length);
  const moving = new Set(
    [...jobs.values()]
      .filter(({ work }) => work.has("move"))
      .map(({ page }) => page.slug),
  );
  for (const path of goneFolders) {
    const entry = state.folders[path];
    const id = rows.get(entry.slug)?.id;
    const holds = [...rows.values()].some(
      (row) =>
        row.parentId === id &&
        id !== undefined &&
        !row.archivedAt &&
        !leaving.has(row.id) &&
        !moving.has(row.slug),
    );
    // Someone keeps other pages under it: the page stays, as their page.
    if (!holds && (await retire(`${path}/`, entry)) && id) leaving.add(id);
  }

  report.archived = archive.map(({ path }) => path);
  const count = (kind: "create" | "restore" | "update" | "move") =>
    [...jobs.values()].filter(({ work }) => work.has(kind)).length;
  report.created = count("create");
  report.updated = count("update");
  report.moved = count("move");
  report.restored = count("restore");
  const plain = (value: State) =>
    JSON.stringify(value, (name, inner) =>
      name === "mtime" || name === "was"
        ? undefined
        : inner && typeof inner === "object" && !Array.isArray(inner)
          ? Object.fromEntries(
              Object.entries(inner).sort(([a], [b]) => (a < b ? -1 : 1)),
            )
          : inner,
    );
  if (dryRun || !remote) return report;
  if (finished && !jobs.size && !archive.length && plain(next) === plain(state))
    return report;

  // 5. State first, then the pages, then the note that all is done.
  const { zack } = remote;
  const stateFiles = await saveState(remote, next);
  const topLoose = loose("");
  const write = async (status: string) => {
    const doc = await readPage(remote, top.slug);
    const body = topBody(doc?.bodyMd, status, next, stateFiles, topLoose);
    return doc
      ? zack.doc.update({
          slug: top.slug,
          bodyMd: body,
          expectedUpdatedAt: doc.updatedAt,
        })
      : zack.doc.create({
          slug: top.slug,
          title: top.title,
          bodyMd: body,
          project: options.project,
          parent: options.parent,
        });
  };
  let last = Date.parse((await write("Refresh running")).updatedAt);
  const seen = (time: string) => {
    last = Math.max(last, Date.parse(time));
  };
  const attempt = async (
    path: string,
    slug: string,
    work: () => Promise<void>,
  ) => {
    try {
      await work();
    } catch (error) {
      if (errorCode(error) === "conflict")
        report.conflicts.push({
          path,
          slug,
          why: "changed in Zack during the refresh",
        });
      report.failed.push({
        path,
        error: error instanceof Error ? error.message : String(error),
      });
    }
  };
  /** Agents only suggest changes to it, and it is not up for review soon. */
  const protect = async (slug: string) => {
    seen((await zack.doc.update({ slug, fixed: true })).updatedAt);
    await zack.doc.verify({ slug, verifyEveryDays: reviewDays });
  };
  const run = ({ path, page, parent, sort, work, at }: Job) =>
    attempt(path, page.slug, async () => {
      const { slug, title, body, aliases } = page;
      if (work.has("create")) {
        await zack.doc.create({
          slug,
          title,
          bodyMd: body,
          aliases,
          parent,
          sort,
        });
        return protect(slug);
      }
      if (work.has("restore")) {
        const restored = await zack.doc.restore({ slug });
        seen(restored.updatedAt);
        if (at) at = restored.updatedAt;
      }
      if (work.has("update"))
        seen(
          (
            await zack.doc.update({
              slug,
              title,
              bodyMd: body,
              aliases,
              expectedUpdatedAt: at,
            })
          ).updatedAt,
        );
      if (work.has("move") || work.has("restore"))
        await zack.doc.move({ slug, parent, sort });
      if (work.has("protect")) await protect(slug);
    });
  // Parents before their subfolders; the notes then go side by side.
  for (const { path } of folderItems) {
    const job = jobs.get(path);
    if (job) await run(job);
  }
  await each(
    items.flatMap(({ path }) => jobs.get(path) ?? []),
    parallel,
    run,
  );
  for (const { path, slug } of archive)
    await attempt(path, slug, async () => {
      seen((await zack.doc.archive({ slug })).updatedAt);
    });
  if (report.failed.length) return report;
  await write(`Last refresh: ${new Date(last).toISOString()}`);
  // Nothing links to the old state any more.
  for (const id of before?.stateFiles ?? [])
    await zack.file.delete({ id }).catch(() => undefined);
  return report;
}
