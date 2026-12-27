import { isUtf8 } from "node:buffer";
import { createHash, randomUUID } from "node:crypto";
import { type BigIntStats, constants } from "node:fs";
import {
  type FileHandle,
  lstat,
  readdir,
  readFile,
  realpath,
} from "node:fs/promises";
import { homedir } from "node:os";
import { extname, isAbsolute, join, relative, sep } from "node:path";
import { maxFileSize, maxLineSetSize } from "@zack/core/file-limit";
import { questionList } from "@zack/core/line-question";
import { parseTree, visit } from "jsonc-parser";
import {
  chmod,
  link,
  mkdir,
  open,
  rename,
  rm,
  rmdir,
  unlink,
} from "./home-fs.ts";
import { type Converter, convertFile, convertible } from "./line-convert.ts";

const mb = 1024 * 1024;
const day = 24 * 60 * 60_000;
const uuid =
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const documents = new Map([
  ["pdf", "application/pdf"],
  ["txt", "text/plain"],
  ["md", "text/markdown"],
  ["csv", "text/csv"],
  ["json", "application/json"],
  ["zip", "application/zip"],
  [
    "docx",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  ],
  ["xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"],
]);
const binary = "application/octet-stream";

export type IncomingFile = {
  inline?: boolean;
  name: string;
  mime: string;
  size: number;
  caption: string;
  forwarded: boolean;
};
export type KeptFile = {
  name: string;
  folder: string;
  stamp: string;
  hash: string;
  markdown?: { stamp: string; hash: string };
};
type Keep = {
  telegram: string;
  saved?: KeptFile;
  convert?: Converter;
  save: (file: KeptFile) => Promise<void>;
};
export type TurnFiles = {
  manifest: string;
  inputs: (IncomingFile & {
    path: string;
    markdown?: string;
    content?: string;
  })[];
  images: string[];
};
export type MissingFile = { n: number; name?: string };
export type Snapshots = { files: SpoolFile[]; missing: MissingFile[] };
export type SpoolFile = {
  key: string;
  name: string;
  mime: string;
  kind: "photo" | "document";
  size: number;
  expiresAt: string;
};

export class FileProblem extends Error {
  constructor(
    readonly sentence: "line.fileCount" | "line.fileLink" | "line.fileIgnore",
  ) {
    super("Cannot use this file.");
  }
}

// A filesystem or JSON error may include the path or part of the message.
function refused(error?: unknown): never {
  if (error instanceof FileProblem) throw error;
  throw new Error("Cannot use this file.");
}

function cleanName(raw: string) {
  const leaf = raw.split(/[\\/]/).at(-1) ?? "";
  const name = leaf
    .replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, "")
    .replace(/^[a-z]:/i, "")
    .trim();
  return (
    [...name]
      .slice(0, 120)
      .join("")
      .replace(/[. ]+$/, "") || "file"
  );
}

const extension = (name: string) => extname(name).slice(1).toLowerCase();

// Never select a native image reader by a name or a claimed MIME type.
function raster(bytes: Buffer) {
  if (
    bytes.length >= 57 &&
    bytes.subarray(0, 8).equals(Buffer.from("89504e470d0a1a0a", "hex")) &&
    bytes.readUInt32BE(8) === 13 &&
    bytes.toString("latin1", 12, 16) === "IHDR" &&
    bytes.readUInt32BE(16) &&
    bytes.readUInt32BE(20)
  ) {
    let data = false;
    for (let i = 33; i + 12 <= bytes.length; ) {
      const size = bytes.readUInt32BE(i);
      if (i + 12 + size > bytes.length) break;
      const type = bytes.toString("latin1", i + 4, i + 8);
      if (type === "IEND") {
        if (data && !size && bytes.readUInt32BE(i + 8) === 0xae426082)
          return "png";
        break;
      }
      if (size && type === "IDAT") data = true;
      i += 12 + size;
    }
  }
  if (bytes.length > 4 && bytes.readUInt16BE(0) === 0xffd8) {
    // Look for a frame with dimensions before the first scan.
    let frame = false;
    for (let i = 2; i + 4 < bytes.length && bytes[i] === 0xff; ) {
      const marker = bytes[i + 1];
      const length = bytes.readUInt16BE(i + 2);
      if (length < 2 || i + length + 2 > bytes.length) break;
      if (marker === 0xda) {
        if (
          frame &&
          length >= 8 &&
          bytes.indexOf(Buffer.from([0xff, 0xd9]), i + length + 3) >= 0
        )
          return "jpg";
        break;
      }
      if (
        marker >= 0xc0 &&
        marker <= 0xc2 &&
        length >= 11 &&
        bytes.readUInt16BE(i + 5) &&
        bytes.readUInt16BE(i + 7)
      )
        frame = true;
      i += 2 + length;
    }
  }
}

const hash = (data: Uint8Array) =>
  createHash("sha256").update(data).digest("hex");

function inboxName(raw: string) {
  const safe =
    raw
      .split(/[\\/]/)
      .at(-1)
      ?.replace(/[^\p{L}\p{N}_. -]/gu, "_")
      .replace(/[. ]+$/, "")
      .trim() || "file";
  const bytes = Buffer.from(safe);
  if (bytes.length <= 120) return safe;
  const start = bytes
    .subarray(0, 53)
    .toString()
    .replace(/\uFFFD$/, "");
  const end = bytes
    .subarray(-53)
    .toString()
    .replace(/^\uFFFD+/, "");
  return `${start}-${hash(bytes).slice(0, 12)}-${end}`;
}

function components(path: string) {
  const parts = path.split(sep === "/" ? "/" : /[\\/]/);
  for (const name of parts) {
    if (
      !name ||
      /[. ]$|[\\:<>"|?*\p{Cc}]/u.test(name) ||
      /^(con(in\$|out\$)?|prn|aux|nul|clock\$|com[0-9¹²³]|lpt[0-9¹²³]) *(?:\.|$)/i.test(
        name,
      )
    )
      refused();
  }
  return parts;
}

// A remount can change the device number. Use it only for live checks.
const savedId = (info: BigIntStats) => `${info.ino}:${info.birthtimeNs}`;
const identity = (info: BigIntStats) => `${info.dev}:${savedId(info)}`;
const matches = (saved: string, info: BigIntStats) =>
  saved.replace(/^\d+:(?=\d+:)/, "") === savedId(info);
type Root = { path: string; info: BigIntStats };
const inspect = (path: string) => lstat(path, { bigint: true });

async function rootOf(path: string): Promise<Root> {
  const info = await inspect(path);
  if (!info.isDirectory() || (await realpath(path)) !== path || !info.ino)
    refused();
  return { path, info };
}

async function checkRoot(root: Root) {
  if (identity((await rootOf(root.path)).info) !== identity(root.info))
    refused();
}

const linux = process.platform === "linux";
const fdPath = (handle: FileHandle) => `/proc/self/fd/${handle.fd}`;
async function mount(handle: FileHandle) {
  const text = await readFile(`/proc/self/fdinfo/${handle.fd}`, "utf8");
  return /^mnt_id:\s*(\d+)$/m.exec(text)?.[1] ?? refused();
}

// On Linux walk from an open directory, so replacing a parent cannot redirect
// the next lookup. Elsewhere check the whole path again against the handle.
async function inDirectory<T>(
  root: Root,
  use: (path: string, dir?: FileHandle) => Promise<T>,
) {
  await checkRoot(root);
  if (!linux) return use(root.path);
  const dir = await open(
    root.path,
    constants.O_DIRECTORY | constants.O_NOFOLLOW,
  );
  try {
    if (identity(await dir.stat({ bigint: true })) !== identity(root.info))
      refused();
    return await use(fdPath(dir), dir);
  } finally {
    await dir.close();
  }
}

async function childDirectory(parent: Root, name: string, privateMode = false) {
  return inDirectory(parent, async (base, dir) => {
    const child = join(base, name);
    let created = true;
    await mkdir(child, { mode: 0o700 }).catch(
      (error: NodeJS.ErrnoException) => {
        if (error.code !== "EEXIST") throw error;
        created = false;
      },
    );
    const info = await inspect(child);
    if (!info.isDirectory() || info.dev !== parent.info.dev) refused();
    const root = { path: join(parent.path, name), info, created };
    await inDirectory(root, async (_, handle) => {
      if (dir && handle && (await mount(handle)) !== (await mount(dir)))
        refused();
      if (privateMode && !created)
        await chmod(handle ? fdPath(handle) : root.path, 0o700);
    });
    return root;
  });
}

async function checked(
  root: Root,
  path: string,
  limit: number,
  optional = false,
) {
  const parts = components(path);
  const absolute = join(root.path, ...parts);
  return inDirectory(root, async (base, dir) => {
    let parent = base;
    let sub: FileHandle | undefined;
    const device = dir && (await mount(dir));
    try {
      for (const name of parts.slice(0, -1)) {
        const child = join(parent, name);
        const info = await inspect(child);
        if (!info.isDirectory() || info.dev !== root.info.dev) refused();
        if (dir) {
          const previous = sub;
          sub = await open(child, constants.O_DIRECTORY | constants.O_NOFOLLOW);
          await previous?.close();
          if (
            identity(await sub.stat({ bigint: true })) !== identity(info) ||
            (await mount(sub)) !== device
          )
            refused();
          parent = fdPath(sub);
        } else parent = child;
      }
      const target = join(parent, parts.at(-1) ?? refused());
      const before = await inspect(target).catch((e: NodeJS.ErrnoException) => {
        if (!optional || e.code !== "ENOENT") refused();
      });
      if (!before) return undefined;
      if (
        !before.isFile() ||
        !before.ino ||
        before.nlink !== 1n ||
        before.dev !== root.info.dev ||
        before.size < 1n ||
        before.size > limit
      )
        refused();
      const file = await open(
        target,
        constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK,
      );
      try {
        const verify = async () => {
          const now = await file.stat({ bigint: true });
          if (
            !now.isFile() ||
            now.nlink !== 1n ||
            identity(now) !== identity(before) ||
            now.size !== before.size ||
            now.ctimeNs !== before.ctimeNs ||
            (dir &&
              ((await realpath(fdPath(file))) !== absolute ||
                (await mount(file)) !== device))
          )
            refused();
          await checkRoot(root);
          let current = root.path;
          for (const part of parts) {
            current = join(current, part);
            const info = await inspect(current);
            if (
              info.isSymbolicLink() ||
              info.dev !== root.info.dev ||
              (current === absolute && identity(info) !== identity(before))
            )
              refused();
          }
          if ((await realpath(absolute)) !== absolute) refused();
        };
        await verify();
        // readFile would keep growing the buffer if the writer appended.
        const bytes = Buffer.alloc(Number(before.size));
        for (let offset = 0; offset < bytes.length; ) {
          const { bytesRead } = await file.read(
            bytes,
            offset,
            bytes.length - offset,
            offset,
          );
          if (!bytesRead) refused();
          offset += bytesRead;
        }
        await verify();
        return bytes;
      } finally {
        await file.close();
      }
    } finally {
      await sub?.close();
    }
  });
}

async function linkNew(source: string, target: string) {
  try {
    await link(source, target);
    return true;
  } catch (error) {
    const { code = "" } = error as NodeJS.ErrnoException;
    if (code === "EEXIST") return false;
    // FAT answers EPERM. A full or read-only disk is a different problem.
    if (/^(EPERM|ENOTSUP|EOPNOTSUPP|ENOSYS|EXDEV|EMLINK)$/.test(code))
      throw new FileProblem("line.fileLink");
    throw error;
  }
}

// Git ignores a symlink here. Never follow or replace an existing entry.
async function ignoreInbox(root: Root, stage: Root) {
  const name = ".gitignore";
  let bytes = await checked(root, name, 4096, true);
  if (!bytes) {
    // A kill during creation must not leave an empty ignore file.
    const temp = randomUUID();
    await writePrivate(stage, temp, "*\n");
    await inDirectory(stage, async (base) => {
      const source = join(base, temp);
      await inDirectory(root, async (dir, handle) => {
        try {
          await linkNew(source, join(dir, name));
        } finally {
          await unlink(source);
        }
        await handle?.sync();
      });
    });
    bytes = await checked(root, name, 4096);
  }
  // "!.gitignore" after the "*" only shows the rule file itself.
  const rule = bytes
    ?.toString()
    .split(/\r?\n/)
    .findLast((line) => line && !/^(#|!\/?\.gitignore$)/.test(line));
  if (rule !== "*") refused();
}

async function writePrivate(
  root: Root,
  name: string,
  data: Uint8Array | string,
) {
  await inDirectory(root, async (base, dir) => {
    const target = join(base, name);
    const temp = `${target}.tmp`;
    const file = await open(temp, "wx", 0o600);
    try {
      try {
        await file.writeFile(data);
        await file.sync();
      } finally {
        await file.close();
      }
      await rename(temp, target);
      if (dir) await dir.sync();
      else if (process.platform !== "win32") {
        const folder = await open(base, "r");
        try {
          await folder.sync();
        } finally {
          await folder.close();
        }
      }
    } finally {
      await rm(temp, { force: true });
    }
  });
}

// The agent can leave links in its scratch space. Unlink those as entries,
// and never descend into a mount or a replacement for this directory.
async function clearTurn(root: Root, device?: string) {
  await inDirectory(root, async (base, dir) => {
    if (dir && (await mount(dir)) !== device) refused();
    for (const entry of await readdir(base)) {
      const path = join(base, entry);
      const info = await inspect(path);
      if (info.isDirectory()) {
        if (info.dev !== root.info.dev) refused();
        await clearTurn({ path: join(root.path, entry), info }, device);
        await rmdir(path);
      } else await unlink(path);
    }
  });
}

export type GroupFolder = {
  root: string;
  parent: string;
  created: boolean;
  topics: Record<string, string>;
  /** Of one person each. An older listener leaves these folders alone. */
  own?: Record<string, string>;
};

const ownFolder =
  /^(main|[1-9]\d{0,18})-[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;

export async function groupTopic(folder: string, link: string, name: string) {
  const root = await rootOf(folder);
  const parent = await childDirectory(root, link, true);
  const topic = await childDirectory(parent, name, true);
  return {
    path: topic.path,
    stamp: savedId(topic.info),
    created: topic.created,
    parent: {
      root: savedId(root.info),
      parent: savedId(parent.info),
      created: parent.created,
    },
  };
}

// A topic can contain links. Use the same checked walk as for turn files.
// A matching name alone never gives us ownership, even below our own root.
export async function removeGroup(
  folder: string,
  link: string,
  saved: GroupFolder,
) {
  if (!uuid.test(link)) refused();
  const root = await rootOf(folder);
  if (savedId(root.info) !== saved.root) return;
  await inDirectory(root, async (base, dir) => {
    const parent = await rootOf(join(folder, link)).catch(
      (error: NodeJS.ErrnoException) => {
        if (error.code !== "ENOENT") throw error;
      },
    );
    if (
      !parent ||
      savedId(parent.info) !== saved.parent ||
      parent.info.dev !== root.info.dev
    )
      return;
    await inDirectory(parent, async (path, handle) => {
      const device = dir && (await mount(dir));
      if (handle && (await mount(handle)) !== device) refused();
      const own = Object.entries(saved.own ?? {});
      if (own.some(([name]) => !ownFolder.test(name))) refused();
      for (const [name, stamp] of [...Object.entries(saved.topics), ...own]) {
        if (!ownFolder.test(name) && !/^(main|[1-9]\d{0,18})$/.test(name))
          refused();
        const child = join(path, name);
        const info = await inspect(child).catch(
          (error: NodeJS.ErrnoException) => {
            if (error.code !== "ENOENT") throw error;
          },
        );
        if (
          !info?.isDirectory() ||
          savedId(info) !== stamp ||
          info.dev !== root.info.dev
        )
          continue;
        await clearTurn({ path: join(parent.path, name), info }, device);
        if (savedId(await inspect(child)) === stamp) await rmdir(child);
      }
    });
    if (
      saved.created &&
      savedId(await inspect(join(base, link))) === saved.parent
    )
      await rmdir(join(base, link)).catch((error: NodeJS.ErrnoException) => {
        if (error.code !== "ENOTEMPTY") throw error;
      });
  });
}

function questions(bytes: Buffer) {
  const text = new TextDecoder("utf8", { fatal: true }).decode(bytes);
  const value = JSON.parse(text);
  // JSON.parse silently takes the last of two identical keys.
  const objects: Set<string>[] = [];
  visit(text, {
    onObjectBegin: () => {
      objects.push(new Set());
    },
    onObjectProperty(key) {
      const keys = objects[objects.length - 1];
      if (keys.has(key)) refused();
      keys.add(key);
    },
    onObjectEnd: () => {
      objects.pop();
    },
  });
  return questionList.parse(value);
}

function selected(bytes: Buffer) {
  const text = new TextDecoder("utf8", { fatal: true }).decode(bytes);
  const data = JSON.parse(text);
  const tree = parseTree(text);
  const list = Array.isArray(data) ? data : [data];
  if (list.length < 1 || list.length > 10)
    throw new FileProblem("line.fileCount");
  return list.map((entry, i) => {
    const node = tree?.type === "array" ? tree.children?.[i] : tree;
    if (typeof entry?.path !== "string" || node?.children?.length !== 1)
      return undefined;
    return entry.path as string;
  });
}

const spool = (key: string) => (uuid.test(key) ? `file-${key}` : refused());

/** A custom program has no trusted work folder and cannot send queued files. */
export async function clearLineSpool(home: string) {
  for (const name of await readdir(home)) {
    if (
      name.startsWith("file-") &&
      uuid.test(name.slice(5).replace(/\.tmp$/, ""))
    )
      await rm(join(home, name), { force: true });
  }
}

function outside(parent: string, child: string) {
  const rel = relative(parent, child);
  return isAbsolute(rel) || rel === ".." || rel.startsWith(`..${sep}`);
}

/** Only for the real folder returned by agentFolder and the private LineStore home. */
export async function openLineFiles(folder: string, home: string) {
  const work = await rootOf(folder).catch(refused);
  const state = await realpath(home).then(rootOf).catch(refused);
  if (
    !outside(folder, state.path) ||
    !outside(state.path, folder) ||
    !outside(folder, await realpath(homedir()).catch(refused))
  )
    refused();

  // Only the private state can say a turn directory is ours. Its name alone
  // is not enough: the agent could also have made one, or replaced it.
  async function recover(name: string) {
    if (!name.startsWith("turn-") || !uuid.test(name.slice(5))) refused();
    const record = await checked(state, name, 1024, true);
    if (!record) return;
    const saved = JSON.parse(record.toString());
    if (!matches(saved.root, work.info)) refused();
    const turn = await rootOf(join(folder, name));
    if (!matches(saved.turn, turn.info)) refused();
    return readQuestions(turn);
  }

  async function readQuestions(turn: Root) {
    await checkRoot(work);
    const bytes = await checked(turn, "questions.json", 4096, true);
    return bytes && questions(bytes);
  }

  async function clean(name: string) {
    const marker = join(state.path, name);
    const record = await checked(state, name, 1024, true);
    if (!record) return;
    const saved = JSON.parse(record.toString());
    if (!matches(saved.root, work.info)) return;
    await inDirectory(work, async (base, dir) => {
      const path = join(base, name);
      const info = await inspect(path).catch((e: NodeJS.ErrnoException) => {
        if (e.code !== "ENOENT") refused();
      });
      if (
        info?.isDirectory() &&
        info.dev === work.info.dev &&
        matches(saved.turn, info)
      ) {
        await clearTurn(
          { path: join(folder, name), info },
          dir && (await mount(dir)),
        );
        await rmdir(path);
      }
    });
    await rm(marker, { force: true });
  }

  async function start() {
    const name = `turn-${randomUUID()}`;
    const path = join(folder, name);
    await inDirectory(work, async (base) => {
      await mkdir(join(base, name), { mode: 0o700 });
    });
    const turn = await rootOf(path);
    await writePrivate(
      state,
      name,
      JSON.stringify({ root: savedId(work.info), turn: savedId(turn.info) }),
    ).catch(async () => {
      await rmdir(path);
      refused();
    });
    try {
      await inDirectory(turn, async (base) => {
        await mkdir(join(base, "in"), { mode: 0o700 });
      });
      const inbox = await rootOf(join(path, "in"));
      const files: TurnFiles = {
        manifest: `${name}/send.json`,
        inputs: [],
        images: [],
      };
      let remainingText = 40_000;
      function excerpt(data: Uint8Array) {
        if (!remainingText || data.includes(0) || !isUtf8(data)) return;
        // Four bytes per code point at most. Ignore a partial trailing one.
        const prefix = new TextDecoder().decode(
          data.subarray(0, remainingText * 4),
          { stream: true },
        );
        const points = Array.from(prefix).slice(0, remainingText);
        remainingText -= points.length;
        return points.join("");
      }
      let keptRoot: Root | undefined;
      async function destination(keep: Keep) {
        if (keep.telegram !== "group" && !/^[1-9]\d{0,19}$/.test(keep.telegram))
          refused();
        const root = await childDirectory(work, ".telegram-inbox");
        await ignoreInbox(root, inbox).catch((error) => {
          // Everyone in the topic can have it changed. Files still go on.
          if (keep.telegram === "group") return;
          if (error instanceof FileProblem) throw error;
          throw new FileProblem("line.fileIgnore");
        });
        keptRoot = root;
        return childDirectory(root, keep.telegram);
      }

      // Stage and sync in the marked turn. Record the inode before publishing
      // it with an exclusive link. A restart sweeps the staging name first.
      async function publish(
        keep: Keep,
        input: IncomingFile,
        data: Uint8Array,
        original?: KeptFile,
      ) {
        const root = await destination(keep);
        if (original && !matches(original.folder, root.info)) refused();
        const temp = randomUUID();
        await writePrivate(inbox, temp, data);
        const time = new Date()
          .toISOString()
          .slice(0, 19)
          .replace(/[-:]/g, "")
          .replace("T", "-");
        const safe = inboxName(input.name);
        const ext = extname(safe);
        const stem = `${time}-${safe.slice(0, safe.length - ext.length)}`;
        const digest = hash(data);
        return inDirectory(inbox, async (base) => {
          const source = join(base, temp);
          const info = await inspect(source);
          if (!info.isFile() || !info.ino || info.nlink !== 1n) refused();
          try {
            return await inDirectory(root, async (dir, handle) => {
              for (let i = 1; ; i++) {
                const name = original
                  ? `${original.name}.md`
                  : stem + (i === 1 ? "" : `-${i}`) + ext;
                const target = join(dir, name);
                const file = {
                  name,
                  folder: savedId(root.info),
                  stamp: savedId(info),
                  hash: digest,
                };
                await keep.save(
                  original
                    ? {
                        ...original,
                        markdown: { stamp: file.stamp, hash: digest },
                      }
                    : file,
                );
                await checkRoot(root);
                if (!(await linkNew(source, target))) {
                  if (original) refused();
                  continue;
                }
                await handle?.sync();
                await checkRoot(root);
                if (identity(await inspect(target)) !== identity(info))
                  refused();
                return file;
              }
            });
          } finally {
            await unlink(source);
          }
        });
      }

      async function restore(input: IncomingFile, keep: Keep) {
        const saved = keep.saved;
        if (!saved) return false;
        const root = await destination(keep);
        // The agent may have edited or replaced it, or a kill came before a
        // free name was found. Leave that file alone and take a new copy.
        if (!matches(saved.folder, root.info)) return false;
        let bytes: Buffer | undefined;
        try {
          bytes = await checked(root, saved.name, 20 * mb, true);
          if (!bytes || hash(bytes) !== saved.hash) return false;
          const info = await inspect(join(root.path, saved.name));
          if (!matches(saved.stamp, info)) return false;
        } catch {
          return false;
        }
        await add(input, bytes, keep, saved);
        return true;
      }

      async function convert(
        keep: Keep,
        converter: Converter,
        input: IncomingFile,
        original: KeptFile,
      ) {
        const root = await destination(keep);
        if (!matches(original.folder, root.info)) refused();
        const name = `${original.name}.md`;
        const previous = await checked(root, name, maxFileSize, true);
        if (previous) {
          const saved = original.markdown;
          if (
            !saved ||
            !matches(saved.stamp, await inspect(join(root.path, name))) ||
            hash(previous) !== saved.hash
          )
            refused();
          return previous;
        }
        const path = join(root.path, original.name);
        const verify = async () => {
          await checkRoot(root);
          const info = await inspect(path);
          if (
            !info.isFile() ||
            info.nlink !== 1n ||
            !matches(original.stamp, info)
          )
            refused();
        };
        await verify();
        const data = await convertFile(converter, path);
        if (!data) refused();
        await verify();
        await publish(keep, input, data, original);
        return data;
      }

      async function add(
        input: IncomingFile,
        data: Uint8Array,
        keep?: Keep,
        restored?: KeptFile,
      ) {
        const { size, caption, forwarded } = input;
        if (
          files.inputs.length >= 10 ||
          size < 1 ||
          size > 20 * mb ||
          size !== data.byteLength
        )
          refused();
        const display = cleanName(input.name);
        const mime = /^[\w.+-]+\/[\w.+-]+$/.test(input.mime)
          ? input.mime
          : binary;
        const image = raster(Buffer.from(data.buffer, data.byteOffset, size));
        const ext = extension(display);
        const suffix = image ?? (documents.has(ext) ? ext : "bin");
        const leaf = `${String(files.inputs.length + 1).padStart(2, "0")}.${suffix}`;
        await checkRoot(work);
        await checkRoot(turn);
        const kept = restored ?? (keep && (await publish(keep, input, data)));
        const copy = `${name}/in/${leaf}`;
        if (!kept || image) await writePrivate(inbox, leaf, data);
        const path =
          kept && keep ? `.telegram-inbox/${keep.telegram}/${kept.name}` : copy;
        let markdown: string | undefined;
        let converted: Uint8Array | undefined;
        if (keep?.convert && kept && convertible(kept.name)) {
          try {
            converted = await convert(keep, keep.convert, input, kept);
            markdown = `${path}.md`;
          } catch {
            keep.convert.stop.throwIfAborted();
            keep.convert.log("could not convert a document");
          }
        }
        const content = input.inline && !image && excerpt(converted ?? data);
        files.inputs.push({
          ...(content && { content }),
          path,
          ...(markdown && { markdown }),
          name: display,
          mime,
          size,
          caption,
          forwarded,
        });
        if (image) files.images.push(copy);
      }
      async function snapshot(many: boolean): Promise<Snapshots | undefined> {
        await checkRoot(work);
        const manifest = await checked(turn, "send.json", 4096, true);
        if (!manifest) return;
        const paths = selected(manifest);
        const result: Snapshots = { files: [], missing: [] };
        let remaining = maxLineSetSize;
        for (const [index, path] of paths.entries()) {
          try {
            if (!path || (!many && index > 0)) refused();
            const file = await copy(path, remaining);
            remaining -= file.size;
            result.files.push(file);
          } catch {
            if (paths.length === 1) refused();
            result.missing.push({
              n: index + 1,
              name: path && cleanName(path),
            });
          }
        }
        return result;
      }
      async function copy(path: string, remaining: number): Promise<SpoolFile> {
        const data =
          (await checked(work, path, Math.min(remaining, maxFileSize))) ??
          refused();
        const name = cleanName(path);
        const image = raster(data);
        const mime =
          image === "jpg"
            ? "image/jpeg"
            : image === "png"
              ? "image/png"
              : (documents.get(extension(name)) ?? binary);
        const key = randomUUID();
        await writePrivate(state, spool(key), data);
        return {
          key,
          name,
          mime,
          size: data.length,
          kind: image && data.length <= 10 * mb ? "photo" : "document",
          expiresAt: new Date(Date.now() + day).toISOString(),
        };
      }
      return {
        files,
        name,
        runHere: <T>(run: (cwd: string) => Promise<T>) =>
          inDirectory(turn, async (path, dir) =>
            run(dir ? `/proc/${process.pid}/fd/${dir.fd}` : path),
          ),
        addGroup: (input: IncomingFile, data: Uint8Array) =>
          add(input, data, { telegram: "group", save: async () => {} }).catch(
            refused,
          ),
        add: (input: IncomingFile, data: Uint8Array, keep?: Keep) =>
          add(input, data, keep).catch(refused),
        restore: (input: IncomingFile, keep: Keep) =>
          restore(input, keep).catch(refused),
        questionPath: `${name}/questions.json`,
        questions: () => readQuestions(turn).catch(refused),
        snapshot: (many = true) => snapshot(many).catch(refused),
        close: async () => {
          try {
            if (keptRoot) await ignoreInbox(keptRoot, inbox).catch(refused);
          } finally {
            await clean(name).catch(refused);
          }
        },
      };
    } catch {
      await clean(name);
      refused();
    }
  }

  async function read(file: SpoolFile) {
    if (!(Date.parse(file.expiresAt) > Date.now())) refused();
    const data = await checked(state, spool(file.key), maxFileSize);
    if (!data || data.length !== file.size) refused();
    return data;
  }

  async function sweep(
    keep: ReadonlySet<string>,
    protectedTurns?: ReadonlySet<string>,
  ) {
    await checkRoot(state);
    for (const entry of await readdir(state.path)) {
      const temp = entry.endsWith(".tmp");
      const name = temp ? entry.slice(0, -4) : entry;
      const key = name.slice(5);
      if (!uuid.test(key) || protectedTurns?.has(name)) continue;
      // Leave the record for another attempt. Other turns still need clearing.
      if (name.startsWith("turn-") && !temp)
        await clean(name).catch(() => undefined);
      else if (name.startsWith("file-") || name.startsWith("turn-")) {
        const path = join(state.path, entry);
        if (
          temp ||
          !keep.has(key) ||
          (await inspect(path)).mtimeMs <= Date.now() - day
        )
          await rm(path, { force: true });
      }
    }
  }

  return {
    start: () => start().catch(refused),
    recover: (name: string) => recover(name).catch(refused),
    read: (file: SpoolFile) => read(file).catch(refused),
    remove: async (key: string) => {
      await checkRoot(state).catch(refused);
      await rm(join(state.path, spool(key)), { force: true }).catch(refused);
    },
    sweep: (keep: ReadonlySet<string>, protectedTurns?: ReadonlySet<string>) =>
      sweep(keep, protectedTurns).catch(refused),
    /** Only while no turn of this folder runs. */
    cleanTurns: async () => {
      for (const name of await readdir(state.path).catch(refused))
        if (name.startsWith("turn-") && uuid.test(name.slice(5)))
          await clean(name).catch(() => undefined);
    },
    clean: (name: string) => {
      if (!name.startsWith("turn-") || !uuid.test(name.slice(5))) refused();
      return clean(name).catch(refused);
    },
    runHere: async <T>(stamp: string, run: (cwd: string) => Promise<T>) => {
      if (stamp !== savedId(work.info)) refused();
      return inDirectory(work, async (path, dir) =>
        run(dir ? `/proc/${process.pid}/fd/${dir.fd}` : path),
      );
    },
  };
}

export type LineFiles = Awaited<ReturnType<typeof openLineFiles>>;
export type FileTurn = Awaited<ReturnType<LineFiles["start"]>>;
