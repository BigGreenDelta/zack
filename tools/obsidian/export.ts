import {
  lstat,
  mkdir,
  readdir,
  readFile,
  realpath,
  utimes,
  writeFile,
} from "node:fs/promises";
import { join, posix, relative, resolve, sep } from "node:path";
import {
  baseName,
  type Kept,
  readFields,
  restorePage,
  setField,
  stripBanner,
  stripDetails,
} from "./markdown.ts";
import {
  allRows,
  currentHash,
  followAddresses,
  isBelow,
  type Row,
  readPage,
  readTop,
} from "./state.ts";
import { folderOf, isImage, linkNames } from "./vault.ts";
import { each, type Remote } from "./zack.ts";

export type ExportReport = {
  /** Notes written with exactly the bytes they came in with. */
  unchanged: number;
  /** Changed in Zack since the last refresh. */
  changed: string[];
  /** Made in Zack. */
  added: string[];
  files: number;
  folders: number;
  /** Notes whose page is archived or deleted in Zack: not written. */
  leftOut: string[];
  /** Live pages moved to where the export does not come by: not written. */
  unreached: string[];
  failed: { path: string; error: string }[];
};

const safeName = (title: string) =>
  title
    .replace(/[\\/:*?"<>|#^[\]\p{Cc}]/gu, "-")
    .replace(/^[.\s]+|[.\s]+$/g, "") || "Untitled";
/** File systems count a name's bytes, 255 of them. */
function shorten(name: string, bytes: number) {
  if (Buffer.byteLength(name) <= bytes) return name;
  let short = "";
  let size = 0;
  for (const char of name) {
    size += Buffer.byteLength(char);
    if (size > bytes) break;
    short += char;
  }
  return short.replace(/[.\s]+$/, "") || "Untitled";
}

/** Paths below one folder. Everything that leads out of it is refused. */
function insideOf(root: string) {
  const parts = (path: string) => {
    const wanted = resolve(root, path);
    const levels = relative(root, wanted).split(sep);
    if (!levels[0] || levels[0] === ".." || join(root, ...levels) !== wanted)
      throw new Error("Not below the target folder: refused.");
    return levels;
  };
  /** Level by level, so that a link on the way is seen, not followed. */
  const make = async (levels: string[]) => {
    let folder = root;
    for (const level of levels) {
      folder = join(folder, level);
      await mkdir(folder).catch((error) => {
        if (error.code !== "EEXIST") throw error;
      });
      if (!(await lstat(folder)).isDirectory())
        throw new Error("A link or file is in the way: refused.");
    }
    return folder;
  };
  return {
    folder: (path: string) => make(parts(path)),
    file: async (path: string) => {
      const levels = parts(path);
      const name = levels.pop() as string;
      return join(await make(levels), name);
    },
  };
}

/** Writes every page below an import's top page as a folder of notes. */
export async function exportVault(
  remote: Remote,
  slug: string,
  target: string,
  parallel = 8,
): Promise<ExportReport> {
  const present = await readdir(target).catch(() => []);
  if (present.length) throw new Error("Export into an empty or new folder.");
  const top = await readTop(remote, slug);
  if (!top) throw new Error(`There is no page "${slug}".`);
  slug = top.slug;
  const { state } = top;
  const rows = await allRows(remote);
  await followAddresses(remote, rows, slug, state);
  const children = new Map<string, Row[]>();
  for (const row of rows.values())
    if (row.parentId)
      children.set(row.parentId, [...(children.get(row.parentId) ?? []), row]);
  const report: ExportReport = {
    unchanged: 0,
    changed: [],
    added: [],
    files: 0,
    folders: 0,
    leftOut: [],
    unreached: [],
    failed: [],
  };

  // Where each page goes. What was moved in Zack moves here too.
  const bySlug = <T extends { slug: string }>(entries: Record<string, T>) =>
    new Map(Object.entries(entries).map(([path, e]) => [e.slug, { path, e }]));
  const notes = bySlug(state.notes);
  const folders = bySlug(state.folders);
  const gone = bySlug(state.gone);
  const taken = new Set(
    [
      ...Object.keys(state.notes),
      ...Object.keys(state.files),
      ...Object.keys(state.folders),
    ].map((path) => path.toLowerCase()),
  );
  const free = (folder: string, name: string, ending: string) => {
    for (let n = 1; ; n++) {
      const end = `${n > 1 ? ` ${n}` : ""}${ending}`;
      const path = posix.join(
        folder,
        `${shorten(name, 255 - Buffer.byteLength(end))}${end}`,
      );
      if (taken.has(path.toLowerCase())) continue;
      taken.add(path.toLowerCase());
      return path;
    }
  };
  type Place = { row: Row; path: string; folder: boolean };
  const places: Place[] = [];
  const reached = new Set<string>([slug]);
  const walk = (parent: string, folder: string) => {
    for (const row of children.get(parent) ?? []) {
      if (reached.has(row.slug)) continue;
      reached.add(row.slug);
      const known = notes.get(row.slug) ?? gone.get(row.slug);
      const isFolder = folders.get(row.slug);
      const before = known?.path ?? isFolder?.path;
      const name = before
        ? posix.basename(before).replace(/\.md$/i, isFolder ? "$&" : "")
        : safeName(row.title);
      const path =
        before !== undefined && folderOf(before) === folder
          ? before
          : row.archivedAt
            ? posix.join(folder, isFolder ? name : `${name}.md`)
            : free(folder, name, isFolder ? "" : ".md");
      // An archived page is not written; the live ones below it are.
      if (!row.archivedAt)
        places.push({ row, path, folder: Boolean(isFolder) });
      walk(row.id, isFolder ? path : path.replace(/\.md$/i, ""));
    }
  };
  const topRow = rows.get(slug);
  if (topRow) walk(topRow.id, "");
  const live = (page: string) => rows.has(page) && !rows.get(page)?.archivedAt;
  for (const [entrySlug, { path }] of notes)
    if (!live(entrySlug)) report.leftOut.push(path);
  for (const [entrySlug, { path, e }] of gone)
    if (e.leftOut && !live(entrySlug)) report.leftOut.push(path);
  // Moved away in Zack, with everything below.
  const away = [...notes, ...folders, ...gone].filter(
    ([page]) => live(page) && !reached.has(page),
  );
  report.unreached = away.map(([, { path }]) => path);
  const awaySlugs = new Set(away.map(([page]) => page));
  for (const page of awaySlugs) {
    const below = isBelow(rows, page);
    for (const { slug } of rows.values())
      if (
        live(slug) &&
        !awaySlugs.has(slug) &&
        !reached.has(slug) &&
        below(slug)
      ) {
        reached.add(slug);
        report.unreached.push(`/wiki/${slug}`);
      }
  }

  // Names for links: the notes as they are now, and files added in Zack.
  // A link to a note that is not written still reads as it did in the vault.
  const written = new Set(places.map(({ row }) => row.slug));
  const placed = Object.fromEntries([
    ...[...notes].flatMap(([page, { path, e }]) =>
      written.has(page) ? [] : [[path, e] as const],
    ),
    ...places.flatMap(({ row, path, folder }) =>
      folder
        ? []
        : [
            [
              path,
              notes.get(row.slug)?.e ??
                gone.get(row.slug)?.e ?? { slug: row.slug },
            ] as const,
          ],
    ),
  ]);
  const names = linkNames(placed, state.files);
  const addedFiles = new Map<string, string>();
  const fileName = (id: string) => {
    const path = addedFiles.get(id);
    return path
      ? { name: posix.basename(path), image: isImage(path) }
      : names.fileName(id);
  };

  const write = async (
    path: string,
    data: string | Uint8Array,
    mtime?: number,
  ) => {
    const file = await inside.file(path);
    await writeFile(file, data, { flag: "wx" });
    if (mtime) await utimes(file, mtime / 1000, mtime / 1000);
  };
  const attempt = async (path: string, work: () => Promise<void>) => {
    try {
      await work();
    } catch (error) {
      report.failed.push({
        path,
        error: error instanceof Error ? error.message : String(error),
      });
    }
  };
  await mkdir(target, { recursive: true });
  const inside = insideOf(await realpath(target));
  for (const { path, folder } of places)
    if (folder)
      await attempt(path, async () => {
        await inside.folder(path);
        report.folders++;
      });
  await each(Object.entries(state.files), 4, ([path, file]) =>
    attempt(path, async () => {
      await write(path, (await remote.download(file.id)).data, file.mtime);
      report.files++;
    }),
  );

  const known = new Set(Object.values(state.files).map(({ id }) => id));
  const fetchAdded = async (text: string) => {
    for (const [, id] of text.matchAll(/\/api\/v1\/files\/([0-9a-f-]{36})/g)) {
      if (known.has(id)) continue;
      known.add(id);
      await attempt(`file ${id}`, async () => {
        const { name, data } = await remote.download(id);
        const dot = posix.extname(name);
        const ending = Buffer.byteLength(dot) > 20 ? "" : dot;
        const path = free(
          "attachments",
          safeName(posix.basename(name, ending)),
          ending,
        );
        await write(path, data);
        addedFiles.set(id, path);
        report.files++;
      });
    }
  };

  // One after another: two pages may show the same new file.
  const changed: {
    path: string;
    page: NonNullable<Awaited<ReturnType<typeof readPage>>>;
    folder: boolean;
  }[] = [];
  await each(places, parallel, ({ row, path, folder }) =>
    attempt(path, async () => {
      const entry = notes.get(row.slug)?.e ?? gone.get(row.slug)?.e;
      const page = await readPage(remote, row.slug);
      if (!page) throw new Error("The page is gone.");
      const hash = currentHash(page, entry ?? folders.get(row.slug)?.e);
      const extras = page.standMd || page.agentNotes || page.verlauf.length;
      if (!extras && hash === (entry ?? folders.get(row.slug)?.e)?.hash) {
        if (entry) {
          await write(
            path,
            entry.kept.full ?? restorePage(page.bodyMd, entry.kept, names),
            entry.mtime,
          );
          report.unchanged++;
        }
        return;
      }
      changed.push({ path, page, folder });
    }),
  );
  for (const { path, page, folder } of changed)
    await attempt(path, async () => {
      const entry = notes.get(page.slug)?.e ?? gone.get(page.slug)?.e;
      const kept: Kept = entry?.kept ?? {};
      const all =
        page.totalVerlaufCount > page.verlauf.length
          ? await remote.zack.doc.get({ slug: page.slug, allVerlauf: true })
          : page;
      const extra = [
        page.standMd && `## Current state\n\n${page.standMd}`,
        page.agentNotes && `## Notes for agents\n\n${page.agentNotes}`,
        all.verlauf.length &&
          `## Log\n\n${all.verlauf.map((e) => `- ${e.at.slice(0, 10)} (${e.kind}, ${e.source}): ${e.text.replace(/\n/g, "\n  ")}`).join("\n")}`,
      ].filter(Boolean);
      const own = stripDetails(page.bodyMd, kept);
      const body = [own.trimEnd(), ...extra].join("\n\n");
      await fetchAdded(body);
      const links = { noteName: names.noteName, fileName };
      let text = restorePage(extra.length ? `${body}\n` : own, kept, links);
      if (folder) {
        // Only what someone wrote on it: the list of files is made anew.
        const rest = stripBanner(page.bodyMd)
          .replace(/^Files no note links to:\n\n(?:- .*(?:\n|$))*\n?/, "")
          .trim();
        if (!rest && !extra.length) return;
        text = restorePage([rest, ...extra].join("\n\n").trim(), {}, links);
        const note = free(path, posix.basename(path), ".md");
        await write(note, `${text}\n`);
        report.added.push(note);
        return;
      }
      const head = kept.head ?? "";
      let newHead = head;
      const oldTitle = entry?.title ?? baseName(path);
      if (page.title !== oldTitle) {
        newHead = setField(newHead, "title", page.title);
        newHead = newHead.replace(
          /^(#[ \t]+)([^\r\n]*?)([ \t]*\r?\n|$)/m,
          (all, mark, old, end) =>
            old === oldTitle ? `${mark}${page.title}${end}` : all,
        );
      }
      const base = baseName(path).toLowerCase();
      const more = page.aliases.filter(
        (alias) =>
          !entry?.aliases.includes(alias) &&
          !entry?.formerly?.includes(alias) &&
          alias !== base,
      );
      const fewer = (entry?.aliases ?? []).filter(
        (alias) => !page.aliases.includes(alias),
      );
      if (more.length || fewer.length) {
        const fields = readFields(newHead);
        const own = fields.aliases ?? fields.alias ?? [];
        const kept = (Array.isArray(own) ? own : own.split(",")).filter(
          (alias) =>
            alias.trim() && !fewer.includes(alias.trim().toLowerCase()),
        );
        newHead = setField(
          newHead,
          fields.aliases === undefined && fields.alias !== undefined
            ? "alias"
            : "aliases",
          [...kept, ...more],
        );
      }
      await write(path, newHead + text.slice(head.length));
      (entry ? report.changed : report.added).push(path);
    });
  // Text people added below the top page's own block.
  const rest = top.body
    .replace(/^[\s\S]*?\nImport state: [^\n]*\n?/, "")
    .trim();
  if (rest) {
    const note = free("", safeName(topRow?.title ?? slug), ".md");
    await fetchAdded(rest);
    await write(
      note,
      `${restorePage(rest, {}, { noteName: names.noteName, fileName })}\n`,
    );
    report.added.push(note);
  }
  return report;
}

export type Difference = { path: string; what: string };
/** Compares two folders byte for byte. */
export async function compareFolders(a: string, b: string) {
  const read = async (root: string) => {
    const found = new Map<string, boolean>();
    for (const entry of await readdir(root, {
      withFileTypes: true,
      recursive: true,
    }))
      found.set(
        posix.join(
          entry.parentPath.slice(root.length).replace(/^\//, ""),
          entry.name,
        ),
        entry.isDirectory(),
      );
    return found;
  };
  const [left, right] = [await read(a), await read(b)];
  const differences: Difference[] = [];
  let same = 0;
  for (const [path, folder] of left) {
    if (!right.has(path)) differences.push({ path, what: "only in the first" });
    else if (folder) continue;
    else if (
      (await readFile(join(a, path))).equals(await readFile(join(b, path)))
    )
      same++;
    else differences.push({ path, what: "different" });
  }
  for (const path of right.keys())
    if (!left.has(path)) differences.push({ path, what: "only in the second" });
  return { same, differences };
}
