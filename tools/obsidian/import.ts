import { readFile } from "node:fs/promises";
import { basename, join, posix } from "node:path";
import { details } from "./details.ts";
import {
  addDetails,
  baseName,
  convertNote,
  frontmatter,
  type Links,
  readFields,
  restorePage,
  stripBanner,
} from "./markdown.ts";
import {
  allRows,
  currentHash,
  type Entry,
  emptyState,
  type FileEntry,
  type FolderEntry,
  folderBody,
  followAddresses,
  isBelow,
  type Page,
  pageHash,
  type Row,
  readPage,
  readTop,
  type State,
  saveState,
  stateLinks,
  topBody,
} from "./state.ts";
import {
  byName,
  folderOf,
  freeSlug,
  isImage,
  leaveOut,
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
  /** Archives also when most notes are gone, or all of them. */
  allowArchive?: boolean;
  /** Makes ordinary pages, which no later refresh touches. */
  final?: boolean;
  /** Notes, files and `folders/` that stay out; their pages are archived. */
  skip?: string[];
  /** What comes along although `skip` names it. */
  keep?: string[];
  parallel?: number;
};
export type Conflict = { path: string; slug: string; why: string };
export type Report = {
  page: string;
  dryRun: boolean;
  /** Why an import without `allowArchive` stops before it writes. */
  refused?: string;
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
  /** Notes and files `skip` names. */
  leftOut: string[];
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
/** Archiving more than this needs a word from the vault's owner. */
const many = { notes: 10, share: 0.2 };
const maxAliases = 20;
const mimes = new Map(
  Object.entries({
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
  }),
);
const mime = (path: string) =>
  mimes.get(posix.extname(path).slice(1).toLowerCase()) ??
  "application/octet-stream";

/** What someone wrote: a template gives many notes the same head and headings. */
const ownLines = (text: string) =>
  text
    .replace(frontmatter, "")
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && !/^#{1,6}(?:\s|$)/.test(line));
const lines = (text: string) =>
  new Set(ownLines(text).filter((line) => line.length > 2));
function likeness(a: Set<string>, b: Set<string>) {
  let shared = 0;
  for (const line of a) if (b.has(line)) shared++;
  return shared / Math.max(a.size, b.size, 1);
}

/** Pairs notes with the pages they had, also after a rename. */
async function matchNotes(
  vault: Vault,
  state: State,
  leftOut: Map<string, Note>,
  remote?: Remote,
) {
  const pairs = new Map<string, string>();
  const old = Object.keys(state.notes);
  // A note that is there and left out was not renamed to another one.
  const missing = new Set(old.filter((path) => !leftOut.has(path)));
  const done = () => ({
    pairs,
    missing: [...missing, ...old.filter((path) => leftOut.has(path))],
  });
  const fresh = new Map(vault.notes);
  const pair = (now: string, before: string) => {
    pairs.set(now, before);
    missing.delete(before);
    fresh.delete(now);
  };
  for (const path of vault.notes.keys())
    if (Object.hasOwn(state.notes, path)) pair(path, path);
  for (const note of [...fresh.values()]) {
    const same = [...missing].filter(
      (path) => state.notes[path].sha === note.sha,
    );
    const best =
      same.find((path) => baseName(path) === baseName(note.path)) ??
      (ownLines(note.text).length ? same[0] : undefined);
    if (best) pair(note.path, best);
  }
  if (!remote || !missing.size || !fresh.size) return done();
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
      named: Number(baseName(note.path) === baseName(before)),
    }));
  });
  scores.sort((a, b) => b.score - a.score || b.named - a.named);
  for (const { now, before, score } of scores)
    if (score >= similar && fresh.has(now) && missing.has(before))
      pair(now, before);
  return done();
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
  formerly: string[],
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
    (alias) => alias && alias !== slug && !formerly.includes(alias),
  );
  const fits = all
    .filter((alias) => alias.length <= 80)
    .slice(0, Math.max(0, maxAliases - formerly.length));
  return { fits, leftOut: all.filter((alias) => !fits.includes(alias)) };
}

class Busy extends Error {
  constructor() {
    super(
      "Stopped: another refresh is running, or was started after this one. Run it again when the other one is done.",
    );
  }
}

type Item = {
  path: string;
  page: Page;
  /** The section with the properties, for a page that keeps its own text. */
  details?: string;
  sort: number;
  parent: string;
  old?: FolderEntry;
  moved: boolean;
  returned: boolean;
};

export async function importVault(options: ImportOptions): Promise<Report> {
  const { remote, dryRun = false, parallel = 8 } = options;
  if (!remote && !dryRun) throw new Error("An import needs a Zack server.");
  const vault = await readVault(options.folder);
  const leftOut = leaveOut(vault, options.skip ?? [], options.keep ?? []);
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
  if (before) top.slug = before.slug;
  if (rows.get(top.slug)?.archivedAt)
    throw new Error(`The page "${top.slug}" is archived. Restore it first.`);
  const state = before?.state ?? emptyState();
  if (state.final && (before?.finished || !options.final))
    throw new Error(
      `"${top.slug}" was imported for good: its pages are changed in Zack now. ${before?.finished ? "Use the export to bring them back, or --page for another import." : "That import stopped half-way: run it again with --final."}`,
    );
  if (remote && before) await followAddresses(remote, rows, top.slug, state);
  const next = emptyState();
  if (options.final) next.final = true;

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
    leftOut: [...leftOut.notes.keys(), ...leftOut.files],
    keptWhole: [],
    callouts: 0,
    headingLinks: 0,
    comments: [],
    aliasesLeftOut: [],
  };

  // 1. Which page belongs to which note and folder.
  const { pairs, missing } = await matchNotes(
    vault,
    state,
    leftOut.notes,
    remote,
  );
  const force = new Set(options.overwrite);
  const forced = (path: string) => force.has(path) || force.has("all");
  const children = new Map<string, Row[]>();
  for (const row of rows.values())
    if (row.parentId && !row.archivedAt)
      children.set(row.parentId, [...(children.get(row.parentId) ?? []), row]);
  const going = missing.filter((path) => {
    if (leftOut.notes.has(path)) return false;
    const { slug, edited } = state.notes[path];
    const row = rows.get(slug);
    return (
      row &&
      !row.archivedAt &&
      !children.has(row.id) &&
      (!edited || forced(path))
    );
  });
  const had = Object.keys(state.notes).length;
  if (!options.allowArchive) {
    if (!vault.notes.size) report.refused = "The folder has no notes.";
    else if (going.length > many.notes && going.length > had * many.share)
      report.refused = `${going.length} of ${had} notes are gone from the folder, and their pages would be archived.`;
    if (report.refused && !dryRun)
      throw new Error(
        `${report.refused} Nothing was written. Check the folder; if it is right, add --allow-archive.`,
      );
  }
  const folders = matchFolders(vault, state, pairs);
  const taken = new Set([
    top.slug,
    ...rows.keys(),
    ...[state.notes, state.folders, state.gone].flatMap((entries) =>
      Object.values(entries).flatMap(({ slug, formerly = [] }) => [
        slug,
        ...formerly,
      ]),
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
  const find = linkIndex(
    [...vault.notes.values(), ...leftOut.notes.values()],
    vault.files.keys(),
  );
  /** A page that is archived in the end; a link still opens it. */
  const archivedPage = (path: string) => {
    const slug = (state.notes[path] ?? state.gone[path])?.slug;
    return slug && rows.has(slug)
      ? ({ kind: "note", slug, leftOut: true } as const)
      : undefined;
  };
  const notePages = Object.fromEntries(
    [...vault.notes.keys()].map((path) => [
      path,
      {
        slug: slugs.get(path) as string,
        formerly: oldEntry(path)?.formerly,
      },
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
        if (leftOut.notes.has(found.path)) return archivedPage(found.path);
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
    const last = options.final
      ? details(readFields(note.text), links)
      : undefined;
    const result = convertNote(
      note.text,
      note.title,
      path,
      slug,
      links,
      last?.text,
    );
    if (result.kept.full !== undefined) report.keptWhole.push(path);
    report.callouts += result.callouts;
    report.headingLinks += result.places + (last?.places ?? 0);
    if (/%%[\s\S]*?%%/.test(note.text)) report.comments.push(path);
    for (const target of [...result.unresolved, ...(last?.unresolved ?? [])])
      report.unresolved.push({ note: path, target });
    const old = oldEntry(path);
    const formerly = old?.formerly;
    const aliases = pageAliases(note, slug, noteNames, titles, formerly ?? []);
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
      ...(formerly ? { formerly } : {}),
    };
    const from = pairs.get(path);
    items.push({
      path,
      page,
      details: last?.text,
      sort: 10,
      parent: parentOf(path),
      old,
      moved: from !== undefined && oldParent(from) !== parentOf(path),
      returned: from === undefined && old !== undefined,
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
    const from = folders.get(path);
    const old = from === undefined ? undefined : state.folders[from];
    next.folders[path] = {
      slug: page.slug,
      hash: pageHash(page),
      ...(old?.formerly ? { formerly: old.formerly } : {}),
    };
    return {
      path: `${path}/`,
      page,
      sort: 0,
      parent: parentOf(path),
      old,
      moved: from !== undefined && oldParent(from) !== parentOf(path),
      returned: false,
    };
  });

  // 4. What has to happen, and what someone changed in Zack meanwhile.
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
    if (!item.old) return;
    const old = item.old as Entry;
    entries[path] = {
      ...old,
      edited: true,
      ...(item.details ? { kept: { ...old.kept, details: item.details } } : {}),
    };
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
    const replace = forced(item.path);
    const hash = pageHash(item.page);
    if (!item.old || (!row && (!finished || replace))) work.add("create");
    else if (!row) return conflict(item, "deleted in Zack");
    else {
      if (row.archivedAt) {
        if (!item.returned && finished && !replace)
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
        const current = currentHash(doc, item.old);
        if (current !== hash) {
          if (!known(item.old).includes(current) && !replace)
            return conflict(item, "changed in Zack");
          work.add("update");
          at = doc.updatedAt;
          was = current;
        }
      }
      if (item.moved) work.add("move");
      if (
        options.final
          ? row.verifyEveryDays === reviewDays
          : !finished && row.verifyEveryDays !== reviewDays
      )
        work.add("protect");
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
  const archive: { path: string; entry: FolderEntry }[] = [];
  for (const [path, entry] of Object.entries(state.gone))
    if (!Object.hasOwn(next.notes, path)) next.gone[path] = entry;
  const leaving = new Set<string>();
  const reason = (path: string) =>
    leftOut.notes.has(path) ? "left out" : "deleted in Obsidian";
  const retire = async (path: string, entry: FolderEntry) => {
    const row = rows.get(entry.slug);
    if (!row || row.archivedAt) return true;
    const doc = remote && (await readPage(remote, entry.slug));
    if (
      !(doc && known(entry).includes(currentHash(doc, entry))) &&
      !forced(path)
    ) {
      report.conflicts.push({
        path,
        slug: entry.slug,
        why: `${reason(path)}, changed in Zack`,
      });
      return false;
    }
    archive.push({ path, entry });
    leaving.add(row.id);
    return true;
  };
  const keptFolders = new Set(folders.values());
  const parents = new Map([...rows.values()].map((r) => [r.id, r.parentId]));
  const depth = ({ slug }: { slug: string }) => {
    let steps = 0;
    let id = rows.get(slug)?.id;
    while (id && steps < rows.size) {
      id = parents.get(id) ?? undefined;
      steps++;
    }
    return steps;
  };
  const moving = new Set(
    [...jobs.values()]
      .filter(({ work }) => work.has("move"))
      .map(({ page }) => page.slug),
  );
  // Deepest first, so a page is empty once those below it have gone.
  type Leftover = { path: string; note?: Entry; entry: FolderEntry };
  const leftovers = [
    ...missing.map((path): Leftover => {
      const note = state.notes[path];
      return { path, note, entry: note };
    }),
    ...Object.entries(state.folders).flatMap(([path, entry]): Leftover[] =>
      keptFolders.has(path) ? [] : [{ path, entry }],
    ),
    // What a refresh did not archive any more because it stopped.
    ...Object.entries((!finished && state.leaving) || {}).flatMap(
      ([path, entry]): Leftover[] => {
        if (path.endsWith("/")) return [{ path: path.slice(0, -1), entry }];
        const note = next.gone[path];
        return note ? [{ path, note, entry }] : [];
      },
    ),
  ]
    .map((item) => ({ ...item, depth: depth(item.entry) }))
    .sort((a, b) => b.depth - a.depth);
  /** Pages that stay as they are, but not as copies after a final import. */
  const release = new Set<string>();
  for (const { path, note, entry } of leftovers) {
    const row = rows.get(entry.slug);
    const holds =
      row &&
      !row.archivedAt &&
      children
        .get(row.id)
        ?.some(({ id, slug }) => !leaving.has(id) && !moving.has(slug));
    // Someone keeps other pages under it: the page stays, as their page.
    if (!note) {
      if (holds || !(await retire(`${path}/`, entry))) release.add(entry.slug);
    } else if (holds) {
      report.conflicts.push({
        path,
        slug: entry.slug,
        why: `${reason(path)}, has pages below it in Zack`,
      });
      next.notes[path] = note;
      delete next.gone[path];
    } else if (await retire(path, entry)) next.gone[path] = note;
    else {
      next.notes[path] = { ...note, edited: true };
      delete next.gone[path];
    }
  }

  for (const [path, note] of Object.entries(next.gone))
    if (leftOut.notes.has(path)) next.gone[path] = { ...note, leftOut: true };

  if (archive.length)
    next.leaving = Object.fromEntries(
      archive.map(({ path, entry }) => [path, entry]),
    );
  report.archived = archive.map(({ path }) => path);
  const count = (kind: "create" | "restore" | "update" | "move") =>
    [...jobs.values()].filter(({ work }) => work.has(kind)).length;
  report.created = count("create");
  report.updated = count("update");
  report.moved = count("move");
  report.restored = count("restore");
  const plain = (value: State) =>
    JSON.stringify(
      { ...value, previous: undefined, leaving: undefined },
      (name, inner) =>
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
  // The version before a stopped refresh is the last whole one: keep it too.
  next.previous = [
    ...(before?.stateFiles ?? []),
    ...((!finished && state.previous) || []),
  ];
  const stateFiles = await saveState(remote, next);
  const topLoose = loose("");
  let linked = before?.stateFiles.join();
  const write = async (status: string) => {
    for (let tries = 3; ; tries--) {
      const doc = await readPage(remote, top.slug);
      if ((doc && stateLinks(doc.bodyMd).join()) !== linked) throw new Busy();
      const body = topBody(doc?.bodyMd, status, next, stateFiles, topLoose);
      try {
        const written = doc
          ? await zack.doc.update({
              slug: top.slug,
              bodyMd: body,
              expectedUpdatedAt: doc.updatedAt,
            })
          : await zack.doc.create({
              slug: top.slug,
              title: top.title,
              bodyMd: body,
              project: options.project,
              parent: options.parent,
            });
        linked = stateFiles.join();
        return written;
      } catch (error) {
        // Someone was faster: look again at whose page it is now.
        if (errorCode(error) !== "conflict" || tries <= 1) throw error;
      }
    }
  };
  const remove = async (ids: string[]) => {
    for (const id of ids) await zack.file.delete({ id }).catch(() => undefined);
  };
  const started = await write("Refresh running").catch(async (error) => {
    // Nothing links to what this run uploaded.
    if (error instanceof Busy)
      await remove([
        ...stateFiles,
        ...uploads.map((path) => next.files[path].id),
      ]);
    throw error;
  });
  let last = Date.parse(started.updatedAt);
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
    if (options.final) {
      seen((await zack.doc.update({ slug, fixed: false })).updatedAt);
      await zack.doc.verify({ slug, verifyEveryDays: null });
      return;
    }
    seen((await zack.doc.update({ slug, fixed: true })).updatedAt);
    await zack.doc.verify({ slug, verifyEveryDays: reviewDays });
  };
  const run = ({ path, page, parent, sort, work, at, old }: Job) =>
    attempt(path, page.slug, async () => {
      const { slug, title, body } = page;
      const aliases = [...(old?.formerly ?? []), ...page.aliases];
      if (work.has("create")) {
        await zack.doc.create({
          slug,
          title,
          bodyMd: body,
          aliases,
          parent,
          sort,
        });
        return options.final ? undefined : protect(slug);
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
              ...(options.final ? { fixed: false } : {}),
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
  for (const { path, entry } of archive)
    await attempt(path, entry.slug, async () => {
      seen((await zack.doc.archive({ slug: entry.slug })).updatedAt);
    });
  if (options.final) {
    // What stays as people left it in Zack is no copy any more either.
    for (const { slug } of report.conflicts) release.add(slug);
    const own = new Map(items.map((item) => [item.page.slug, item.details]));
    const below = isBelow(rows, top.slug);
    const done = new Set([...jobs.values()].map(({ page }) => page.slug));
    const boxed = [...rows.values()].filter(
      (row) =>
        !row.archivedAt &&
        !leaving.has(row.id) &&
        (release.has(row.slug) ||
          (row.verifyEveryDays === reviewDays &&
            !done.has(row.slug) &&
            below(row.slug))),
    );
    await each(boxed, parallel, ({ slug }) =>
      attempt(slug, slug, async () => {
        const doc = await readPage(remote, slug);
        if (!doc) return;
        const last = own.get(slug) ?? "";
        const bare = stripBanner(doc.bodyMd);
        const text = bare.includes(last) ? bare : addDetails(bare, last);
        if (text === doc.bodyMd && !release.has(slug)) return;
        await zack.doc.update({
          slug,
          bodyMd: text,
          expectedUpdatedAt: doc.updatedAt,
        });
        await protect(slug);
      }),
    );
  }
  if (report.failed.length) return report;
  await write(`Last refresh: ${new Date(last).toISOString()}`);
  // The state before stays for one more round: the page may be restored.
  if (finished) await remove(state.previous ?? []);
  return report;
}
