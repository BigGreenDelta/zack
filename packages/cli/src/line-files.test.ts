import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import {
  link,
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rename,
  rm,
  stat,
  symlink,
  truncate,
  unlink,
  utimes,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { maxFileSize } from "@zack/core/file-limit";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as homeFs from "./home-fs.ts";
import { converterCommand, convertFile } from "./line-convert.ts";
import {
  FileProblem,
  type FileTurn,
  type LineFiles,
  openLineFiles,
} from "./line-files.ts";

let base: string;
let folder: string;
let home: string;
let files: LineFiles;
let turn: FileTurn;
let manifest: string;
const input = {
  name: "draft.txt",
  mime: "text/plain",
  size: 1,
  caption: "",
  forwarded: false,
};
const one = Buffer.from("x");
const select = (path: string) => writeFile(manifest, JSON.stringify({ path }));
const refused = "Cannot use this file.";

beforeEach(async () => {
  base = await mkdtemp(join(tmpdir(), "workspace-"));
  folder = join(base, "work");
  home = join(base, "state");
  await Promise.all([mkdir(folder), mkdir(home, { mode: 0o700 })]);
  files = await openLineFiles(folder, home);
  turn = await files.start();
  manifest = join(folder, turn.files.manifest);
});
afterEach(async () => {
  vi.restoreAllMocks();
  await rm(base, { recursive: true, force: true });
});

it("keeps ordered private inputs and never uses supplied names as paths", async () => {
  for (const name of [
    "c:\\docs/../--image\u0000\u202e.PDF",
    "/a/bad.jpg",
    ".\r\n",
    "🐈".repeat(121),
  ])
    await turn.add({ ...input, name, mime: "image/jpeg" }, one);
  expect(turn.files.images).toEqual([]);
  expect(turn.files.inputs.map((entry) => entry.name)).toEqual([
    "--image.PDF",
    "bad.jpg",
    "file",
    "🐈".repeat(120),
  ]);
  expect(turn.files.inputs.map((entry) => entry.path.split("/").pop())).toEqual(
    ["01.pdf", "02.bin", "03.bin", "04.bin"],
  );
  for (const { path } of turn.files.inputs) {
    const target = join(folder, path);
    expect(await readFile(target)).toEqual(one);
    expect((await stat(target)).mode & 0o777).toBe(0o600);
    expect((await stat(dirname(target))).mode & 0o777).toBe(0o700);
  }
  expect((await stat(dirname(manifest))).mode & 0o777).toBe(0o700);
  await turn.close();
  expect(await readdir(folder)).toEqual([]);
});

it("bounds input lengths and part counts before adding to the prompt", async () => {
  const limit = 20 * 1024 * 1024;
  for (const [size, data] of [
    [0, Buffer.alloc(0)],
    [2, one],
    [limit + 1, Buffer.alloc(limit + 1)],
  ] as const)
    await expect(turn.add({ ...input, size }, data)).rejects.toThrow(refused);
  expect(turn.files.inputs).toHaveLength(0);
  await turn.add({ ...input, size: limit }, Buffer.alloc(limit));
  for (let i = 1; i < 10; i++) await turn.add(input, one);
  await expect(turn.add(input, one)).rejects.toThrow(refused);
  expect(turn.files.inputs).toHaveLength(10);
});

it("refuses to follow a replaced inbox or overwrite a staged temporary file", async () => {
  const inbox = join(dirname(manifest), "in");
  const temp = join(inbox, "01.txt.tmp");
  await writeFile(temp, "other");
  await expect(turn.add(input, one)).rejects.toThrow(refused);
  expect(await readFile(temp, "utf8")).toBe("other");
  await rename(inbox, join(folder, "kept"));
  await symlink(home, inbox, "junction");
  await expect(turn.add(input, one)).rejects.toThrow(refused);
  expect(await readdir(home)).toHaveLength(1);
  expect(turn.files.inputs).toEqual([]);
});

it("only an explicit single path can request a snapshot", async () => {
  const path = "private-name.txt";
  await writeFile(join(folder, path), one);
  expect(await turn.snapshot()).toBeUndefined();
  for (const text of [
    "",
    "a".repeat(4097),
    "bad json",
    "null",
    "[]",
    "{}",
    '{"path":1}',
    JSON.stringify({ path, recipient: "other" }),
    JSON.stringify({ path, other: path }),
    '{"path":"no","path":"private-name.txt"}',
    '{"path":"private-name.txt","p\\u0061th":"private-name.txt"}',
  ]) {
    await writeFile(manifest, text);
    await expect(turn.snapshot()).rejects.toThrow(
      text === "[]" ? new FileProblem("line.fileCount") : new Error(refused),
    );
  }
  expect(await readdir(home)).toHaveLength(1);
});

it("rejects ambiguous, absolute, alternate stream and device paths", async () => {
  await writeFile(join(folder, "safe"), one);
  await mkdir(join(folder, "here"));
  for (const path of [
    "",
    ".",
    "..",
    "here/../safe",
    "./safe",
    "here//safe",
    "../safe",
    join(folder, "safe"),
    "\\\\server\\share",
    "//server/share",
    "C:\\data",
    "Z:/data",
    "d:safe",
    "\\\\?\\C:\\data",
    "here\\..\\safe",
    "safe:stream",
    "here:a",
    "CON",
    "nul.txt",
    "LPT1",
    "COM¹.ico",
    "safe.",
    "safe ",
    "a\u0000b",
    "safe\n",
  ]) {
    // A number of these are ordinary filenames on Unix.
    if (path && !/[\\/\0]/.test(path) && ![".", ".."].includes(path))
      await writeFile(join(folder, path), one);
    await select(path);
    await expect(turn.snapshot()).rejects.toThrow(refused);
  }
  expect(await readdir(home)).toHaveLength(1);
});

it("refuses links inside and outside the work folder, including the manifest", async () => {
  const outside = join(home, "data");
  const file = join(folder, "inside");
  await writeFile(outside, one);
  await writeFile(file, one);
  await symlink(home, join(folder, "jump"), "junction");
  await symlink(outside, join(folder, "link"));
  await symlink(file, join(folder, "alias"));
  await link(outside, join(folder, "hard"));
  await mkdir(join(folder, "sub"));
  await symlink(join(folder, "sub"), join(folder, "other"), "dir");
  await writeFile(join(folder, "sub", "data"), one);
  for (const path of [
    "jump/data",
    "link",
    "alias",
    "hard",
    "sub",
    "other/data",
  ]) {
    await select(path);
    await expect(turn.snapshot()).rejects.toThrow(refused);
  }
  await select("inside");
  const copy = join(folder, "copy");
  await link(manifest, copy);
  await expect(turn.snapshot()).rejects.toThrow(refused);
  await unlink(manifest);
  await symlink(copy, manifest);
  await expect(turn.snapshot()).rejects.toThrow(refused);
  await unlink(manifest);
  await mkdir(manifest);
  await expect(turn.snapshot()).rejects.toThrow(refused);
});

it.each(["manifest", "selected file", "directory"])(
  "refuses a swapped %s between inspection and open",
  async (which) => {
    await mkdir(join(folder, "sub"));
    const path = join(folder, "sub", "answer");
    await writeFile(path, "original");
    await select("sub/answer");
    await writeFile(join(home, "answer"), "other");
    const original = homeFs.open;
    let swapped = false;
    const leaf =
      which === "manifest"
        ? "send.json"
        : which === "directory"
          ? "sub"
          : "answer";
    vi.spyOn(homeFs, "open").mockImplementation(async (target, flags, mode) => {
      if (!swapped && String(target).endsWith(`/${leaf}`)) {
        swapped = true;
        const victim =
          which === "manifest"
            ? manifest
            : which === "directory"
              ? dirname(path)
              : path;
        await rename(victim, join(folder, "original"));
        if (which === "directory") await symlink(home, victim, "junction");
        else
          await writeFile(
            victim,
            which === "manifest" ? '{"path":"sub/answer"}' : "changed!",
          );
      }
      return original(target, flags, mode);
    });
    await expect(turn.snapshot()).rejects.toThrow(refused);
    expect(swapped).toBe(true);
    expect(await readdir(home)).toHaveLength(2);
  },
);

it("refuses a changed file during a handle read", async () => {
  const path = join(folder, "answer");
  await writeFile(path, "yes");
  await select("answer");
  const original = homeFs.open;
  let changed = false;
  vi.spyOn(homeFs, "open").mockImplementation(async (target, flags, mode) => {
    const handle = await original(target, flags, mode);
    if (String(target).endsWith("/answer")) {
      const read = handle.read.bind(handle);
      handle.read = (async (...args: Parameters<typeof read>) => {
        await writeFile(path, "different");
        changed = true;
        return read(...args);
      }) as typeof handle.read;
    }
    return handle;
  });
  await expect(turn.snapshot()).rejects.toThrow(refused);
  expect(changed).toBe(true);
  expect(await readdir(home)).toHaveLength(1);
});

it("accepts up to 50 MiB and refuses empty or oversized files", async () => {
  const path = join(folder, "file");
  await writeFile(path, "");
  await select("file");
  await expect(turn.snapshot()).rejects.toThrow(refused);
  await truncate(path, maxFileSize + 1);
  await expect(turn.snapshot()).rejects.toThrow(refused);
  await truncate(path, maxFileSize);
  expect((await turn.snapshot())?.files[0].size).toBe(maxFileSize);
}, 30_000);

it("retries only from private state and sweeps abandoned turns and copies", async () => {
  await mkdir(join(folder, "reports"));
  const path = join(folder, "reports", "result\u202e.pdf");
  await writeFile(path, one);
  await select("reports/result\u202e.pdf");
  const copy = (await turn.snapshot())?.files[0] ?? expect.fail();
  expect(copy).toMatchObject({
    name: "result.pdf",
    mime: "application/pdf",
    size: 1,
    kind: "document",
  });
  const spool = join(home, `file-${copy.key}`);
  expect((await stat(spool)).mode & 0o777).toBe(0o600);
  await writeFile(path, "edited");
  const extra = await files.start();
  await writeFile(
    join(folder, extra.files.manifest),
    JSON.stringify({ path: "reports/result\u202e.pdf" }),
  );
  const abandoned = (await extra.snapshot())?.files[0] ?? expect.fail();
  const other = `turn-${randomUUID()}`;
  await mkdir(join(folder, other));
  await symlink(
    join(folder, "reports"),
    join(dirname(manifest), "link"),
    "dir",
  );
  const restarted = await openLineFiles(folder, home);
  await restarted.sweep(new Set([copy.key]));
  expect((await readdir(folder)).sort()).toEqual(["reports", other]);
  expect(await restarted.read(copy)).toEqual(one);
  await expect(restarted.read(abandoned)).rejects.toThrow(refused);
  await expect(restarted.read({ ...copy, key: "../reports" })).rejects.toThrow(
    refused,
  );
  await expect(restarted.remove("../reports")).rejects.toThrow(refused);
  await expect(
    restarted.read({ ...copy, expiresAt: new Date(0).toISOString() }),
  ).rejects.toThrow(refused);
  expect(await readFile(path, "utf8")).toBe("edited");
  await utimes(spool, 0, 0);
  await restarted.sweep(new Set([copy.key]));
  expect(await readdir(home)).toEqual([]);
  await restarted.remove(copy.key);
});

it("uses the JPEG frame and scan, even for a document with the wrong extension", async () => {
  // A one pixel greyscale frame with one quantization and two Huffman tables.
  const header = `ffd8ffdb004300${"01".repeat(64)}ffc0000b080001000101011100`;
  const table = `01${"00".repeat(16)}`;
  const scan = `ffc4002600${table}10${table}ffda0008010100003f003f`;
  for (const body of [
    `${header}ffd9`,
    `${header}${scan}ffd9`,
    `${header}${scan}ffd90102`,
    header + scan,
  ]) {
    const data = Buffer.from(body, "hex");
    await turn.add({ ...input, size: data.length }, data);
  }
  expect(turn.files.images).toEqual([
    turn.files.inputs[1].path,
    turn.files.inputs[2].path,
  ]);
  expect(turn.files.images[0]).toMatch(/02\.jpg$/);
  await select(turn.files.images[0]);
  const photo = (await turn.snapshot())?.files[0] ?? expect.fail();
  expect(photo).toMatchObject({ kind: "photo", mime: "image/jpeg" });
  await files.remove(photo.key);
  await expect(files.read(photo)).rejects.toThrow(refused);
});

it("accepts trailing bytes after a complete PNG but still requires its end", async () => {
  const png = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
    "base64",
  );
  for (const data of [Buffer.concat([png, one]), png.subarray(0, -1)]) {
    await turn.add({ ...input, size: data.length }, data);
  }
  expect(turn.files.images).toEqual([turn.files.inputs[0].path]);
  expect(turn.files.images[0]).toMatch(/01\.png$/);
});

it("recognizes an abandoned turn after a remount changed its device number", async () => {
  const marker = join(home, dirname(turn.files.manifest));
  const record = JSON.parse(await readFile(marker, "utf8"));
  expect(record.root.split(":")).toHaveLength(2);
  expect(record.turn.split(":")).toHaveLength(2);
  await writeFile(
    marker,
    JSON.stringify({ root: `999:${record.root}`, turn: `999:${record.turn}` }),
  );
  await (await openLineFiles(folder, home)).sweep(new Set());
  expect(await readdir(folder)).toEqual([]);
  expect(await readdir(home)).toEqual([]);
});

it.runIf(process.platform === "linux")(
  "skips one unremovable entry and clears other turns on each restart",
  async () => {
    const odd = Buffer.concat([
      Buffer.from(`${dirname(manifest)}/`),
      Buffer.from([0xff]),
    ]);
    await writeFile(odd, one);
    try {
      await expect(turn.close()).rejects.toThrow(refused);
      for (let i = 0; i < 2; i++) {
        await files.start();
        const restart = await openLineFiles(folder, home);
        await restart.sweep(new Set());
        expect(await readdir(folder)).toEqual([dirname(turn.files.manifest)]);
        expect(await readFile(odd)).toEqual(one);
      }
    } finally {
      await unlink(odd);
    }
    await files.sweep(new Set());
    expect(await readdir(folder)).toEqual([]);
  },
);

it("leaves a replacement directory alone at cleanup", async () => {
  const path = dirname(manifest);
  await rename(path, join(folder, "saved"));
  await mkdir(path);
  await writeFile(manifest, one);
  await expect(turn.snapshot()).rejects.toThrow(refused);
  await turn.close();
  expect(await readFile(manifest)).toEqual(one);
});

it("rejects overlapping, linked and replaced roots", async () => {
  await expect(openLineFiles(base, home)).rejects.toThrow(refused);
  await expect(openLineFiles(home, home)).rejects.toThrow(refused);
  await expect(openLineFiles(join(folder, ".."), folder)).rejects.toThrow(
    refused,
  );
  await rename(folder, join(base, "saved"));
  await symlink(home, folder, "junction");
  await expect(openLineFiles(folder, home)).rejects.toThrow(refused);
  await expect(turn.snapshot()).rejects.toThrow(refused);
  await expect(files.start()).rejects.toThrow(refused);
});

const question = {
  header: "Trip",
  prompt: "When?",
  options: [{ label: "Today", description: "Morning" }, { label: "Friday" }],
  multiple: true,
};
it("reads up to four questions separately from the outgoing file", async () => {
  expect(await turn.questions()).toBeUndefined();
  const path = join(folder, turn.questionPath);
  const list = Array(4).fill(question);
  await writeFile(path, JSON.stringify(list).padEnd(4096));
  await select("note.txt");
  await writeFile(join(folder, "note.txt"), one);
  expect(await turn.questions()).toEqual(list);
  expect((await turn.snapshot())?.files[0]).toMatchObject({ name: "note.txt" });
});

it("rejects malformed questions without quoting their contents", async () => {
  const path = join(folder, turn.questionPath);
  const valid = JSON.stringify([question]);
  for (const bytes of [
    "",
    "[]",
    "{}",
    valid.slice(1),
    Buffer.from([255]),
    valid.padEnd(4097),
    valid.replace('"prompt":', '"prompt":"X","prompt":'),
    JSON.stringify(Array(5).fill(question)),
    ...[
      { header: "x".repeat(65) },
      { prompt: "x".repeat(801) },
      { prompt: "  " },
      { multiple: false },
      { recipient: "elsewhere" },
      { options: [{ label: "one" }] },
      { options: Array.from({ length: 9 }, (_, i) => ({ label: String(i) })) },
      ...[
        { label: "Today " },
        { label: "x".repeat(61) },
        { label: "x", description: "y".repeat(101) },
      ].map((option) => ({ options: [question.options[0], option] })),
    ].map((fields) => JSON.stringify([question, { ...question, ...fields }])),
  ]) {
    await writeFile(path, bytes);
    await expect(turn.questions()).rejects.toThrow(refused);
  }
  await unlink(path);
  await writeFile(manifest, valid);
  await link(manifest, path);
  await expect(turn.questions()).rejects.toThrow(refused);
  await unlink(path);
  await symlink(manifest, path);
  await expect(turn.questions()).rejects.toThrow(refused);
});

it("recovers only the original marked turn's question list", async () => {
  const name = turn.questionPath.split("/")[0];
  const path = join(folder, turn.questionPath);
  await writeFile(path, JSON.stringify([question]));
  const restarted = await openLineFiles(folder, home);
  expect(await restarted.recover(name)).toEqual([question]);
  await rename(dirname(path), join(folder, "other"));
  await mkdir(dirname(path));
  await writeFile(path, JSON.stringify([question]));
  await expect(restarted.recover(name)).rejects.toThrow(refused);
  await expect(restarted.recover("../other")).rejects.toThrow(refused);
});

it("keeps both copies when two listeners publish the same name together", async () => {
  const second = join(base, "other");
  await mkdir(second);
  const other = await (await openLineFiles(folder, second)).start();
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date("2025-02-03T04:05:06Z"));
  try {
    const keep = { telegram: "42", save: async () => {} };
    const file = { ...input, name: "a/notes,1.txt" };
    await Promise.all([
      turn.add(file, one, keep),
      other.add(file, Buffer.from("y"), keep),
    ]);
    await Promise.all([turn.close(), other.close()]);
    const root = join(folder, ".telegram-inbox", "42");
    expect((await readdir(root)).sort()).toEqual([
      "20250203-040506-notes_1-2.txt",
      "20250203-040506-notes_1.txt",
    ]);
    expect(
      await readFile(join(folder, turn.files.inputs[0].path), "utf8"),
    ).toBe("x");
    expect(
      await readFile(join(folder, other.files.inputs[0].path), "utf8"),
    ).toBe("y");
  } finally {
    vi.useRealTimers();
  }
});

it("cuts long names on character boundaries and gives images a separate argument", async () => {
  const png = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
    "base64",
  );
  await turn.add(
    { ...input, size: png.length, name: `${"я".repeat(105)}, cat.png` },
    png,
    { telegram: "42", save: async () => {} },
  );
  const path = turn.files.inputs[0].path;
  const name = path.split("/").at(-1)?.slice(16) ?? "";
  expect(name).toMatch(/^я+-[a-f0-9]{12}-я+_ cat.png$/);
  expect(Buffer.byteLength(name)).toBeLessThanOrEqual(120);
  expect(turn.files.images[0]).toMatch(/^turn-[\w-]+\/in\/01.png$/);
  await turn.close();
  expect(await readFile(join(folder, path))).toEqual(png);
});

it.each([false, true])(
  "refuses links on the way to a kept file (inner %s)",
  async (inner) => {
    const root = join(folder, ".telegram-inbox");
    if (inner) await mkdir(root);
    await symlink(home, inner ? join(root, "42") : root, "junction");
    await expect(
      turn.add(input, one, { telegram: "42", save: async () => {} }),
    ).rejects.toThrow(refused);
    expect(await readdir(home)).toHaveLength(1);
  },
);

it("keeps attachments out of git status and git add", async () => {
  const git = (...args: string[]) =>
    execFileSync("git", args, { cwd: folder, encoding: "utf8" });
  git("init", "-q");
  await turn.add(input, one, { telegram: "42", save: async () => {} });
  await turn.close();
  expect(git("status", "--porcelain")).toBe("");
  git("add", "-A");
  expect(git("ls-files")).toBe("");
});

it("never follows a linked ignore file or publishes an unprotected attachment", async () => {
  const root = join(folder, ".telegram-inbox");
  const outside = join(home, "other");
  const ignore = join(root, ".gitignore");
  await mkdir(root);
  await writeFile(outside, "*\n");
  await symlink(outside, ignore);
  await expect(
    turn.add(input, one, { telegram: "42", save: async () => {} }),
  ).rejects.toThrow(refused);
  expect(await readFile(outside, "utf8")).toBe("*\n");
  expect(await readdir(root)).toEqual([".gitignore"]);
  await unlink(outside);
  await expect(stat(ignore)).rejects.toMatchObject({ code: "ENOENT" });
});

it.each([
  ["*\n!.gitignore\n", true],
  ["*\n# mine\n", true],
  ["*\n!.gitignore\n!*.pdf\n", false],
  ["!.gitignore\n", false],
])(
  "accepts an existing ignore file only if it covers attachments: %j",
  async (rules, ok) => {
    const root = join(folder, ".telegram-inbox");
    await mkdir(root);
    await writeFile(join(root, ".gitignore"), rules);
    const added = turn.add(input, one, {
      telegram: "42",
      save: async () => {},
    });
    if (!ok)
      return expect(added).rejects.toThrow(new FileProblem("line.fileIgnore"));
    await added;
    await turn.close();
    const git = (...args: string[]) =>
      execFileSync("git", args, { cwd: folder, encoding: "utf8" });
    git("init", "-q");
    git("add", "-A");
    expect(git("ls-files")).not.toContain("42/");
  },
);

it.each([
  ["ENOTSUP", "line.fileLink"],
  ["EPERM", "line.fileLink"],
  ["EACCES", undefined],
  ["ENOSPC", undefined],
])(
  "blames hard links only when the disk has none: %s",
  async (code, sentence) => {
    const keep = { telegram: "42", save: async () => {} };
    await turn.add(input, one, keep);
    const fail = vi
      .spyOn(homeFs, "link")
      .mockRejectedValueOnce(
        Object.assign(new Error("private name"), { code }),
      );
    const error = await turn.add(input, one, keep).catch((e) => e);
    fail.mockRestore();
    expect(error).toBeInstanceOf(Error);
    expect(error.sentence).toBe(sentence);
  },
);

it("clears the turn even if the agent opened the ignore file up", async () => {
  await turn.add(input, one, { telegram: "42", save: async () => {} });
  await writeFile(join(folder, ".telegram-inbox", ".gitignore"), "!*\n");
  await expect(turn.close()).rejects.toThrow(refused);
  expect(await readdir(folder)).toEqual([".telegram-inbox"]);
});

it("does not publish a partial file on a full disk or a failed save", async () => {
  const full = Object.assign(new Error("private name"), { code: "ENOSPC" });
  const keep = {
    telegram: "42",
    save: async () => {
      throw full;
    },
  };
  await expect(turn.add(input, one, keep)).rejects.toThrow(refused);
  vi.spyOn(homeFs, "link").mockRejectedValueOnce(full);
  await expect(
    turn.add(input, one, { ...keep, save: async () => {} }),
  ).rejects.toThrow(refused);
  expect(turn.files.inputs).toEqual([]);
  expect(await readdir(join(folder, ".telegram-inbox", "42"))).toEqual([]);
  expect(await readdir(join(dirname(manifest), "in"))).toEqual([]);
});

it("never overwrites a Markdown file or follows a link beside a kept document", async () => {
  const files = join(folder, ".telegram-inbox", "42");
  const log = vi.fn();
  const target = join(home, "untouched");
  await writeFile(target, one);
  await turn.add({ ...input, name: "book.pdf" }, one, {
    telegram: "42",
    save: async ({ name }) => {
      await symlink(target, join(files, `${name}.md`));
    },
    convert: {
      command: "node -e 'console.log(2)'",
      stop: new AbortController().signal,
      log,
    },
  });
  expect(await readFile(target)).toEqual(one);
  expect(log).toHaveBeenCalledExactlyOnceWith("could not convert a document");
  expect(turn.files.inputs[0].markdown).toBeUndefined();
});

it("keeps literal converter arguments when resolving a quoted program", async () => {
  const program = join(base, "reader's program");
  await symlink(process.execPath, program);
  const command = await converterCommand(
    `"${program}" -e 'console.log(JSON.stringify(process.argv.slice(1)))' "" "reader's file" '$HOME; *'`,
  );
  const bytes = await convertFile(
    { command, stop: new AbortController().signal, log: vi.fn() },
    "input.pdf",
  );
  expect(JSON.parse(bytes?.toString() ?? "")).toEqual([
    "",
    "reader's file",
    "$HOME; *",
    "input.pdf",
  ]);
});

it("ends a hung converter and discards its partial output", async () => {
  await expect(
    convertFile(
      {
        command:
          "node -e \"console.log('incomplete');setInterval(()=>{},1000)\"",
        stop: new AbortController().signal,
        log: vi.fn(),
      },
      "input.pdf",
      200,
    ),
  ).rejects.toMatchObject({ name: "TimeoutError" });
});

it("limits the list and its byte total and still copies later small files", async () => {
  const large = "large.bin";
  await writeFile(join(folder, large), one);
  await truncate(join(folder, large), maxFileSize);
  await writeFile(join(folder, "small"), one);
  const list = Array.from({ length: 11 }, () => ({ path: large }));
  await writeFile(manifest, JSON.stringify(list));
  await expect(turn.snapshot()).rejects.toThrow(refused);
  // Reserve one byte, leaving just under 50 MiB after three large files.
  await writeFile(
    manifest,
    JSON.stringify([{ path: "small" }, ...list.slice(0, 4), { path: "small" }]),
  );
  const result = await turn.snapshot();
  expect(result?.files.map((file) => file.size)).toEqual([
    1,
    maxFileSize,
    maxFileSize,
    maxFileSize,
    1,
  ]);
  expect(result?.missing).toEqual([{ n: 5, name: large }]);
});

it("only sends an unambiguous valid list entry and keeps original positions on an older server", async () => {
  await writeFile(join(folder, "safe"), one);
  await writeFile(
    manifest,
    '[{"path":"safe","path":"safe"},{"path":"safe"},null,{"path":"missing"}]',
  );
  const current = await turn.snapshot();
  expect(current?.files).toHaveLength(1);
  expect(current?.missing.map((m) => m.n)).toEqual([1, 3, 4]);
  const old = await turn.snapshot(false);
  expect(old?.files).toHaveLength(0);
  expect(old?.missing.map((m) => m.n)).toEqual([1, 2, 3, 4]);
});

it("shares one 40000 character allowance across UTF-8 files in a turn", async () => {
  const add = (data: Buffer, inline = true) =>
    turn.add({ ...input, inline, size: data.length }, data);
  await add(one, false);
  await add(Buffer.from([0, 65]));
  await add(Buffer.from([255, 65]));
  const text = "😀".repeat(39999);
  await add(Buffer.from(text));
  await add(Buffer.from("abc"));
  await add(one);
  expect(turn.files.inputs.map((f) => f.content)).toEqual([
    undefined,
    undefined,
    undefined,
    text,
    "a",
    undefined,
  ]);
});

it("quotes verified converted Markdown on first use and on restore", async () => {
  const save = vi.fn();
  const keep = {
    telegram: "42",
    save,
    convert: {
      command: "node -e 'console.log(42)'",
      stop: new AbortController().signal,
      log: vi.fn(),
    },
  };
  const file = { ...input, name: "test.pdf", inline: true };
  await turn.add(file, one, keep);
  const saved = save.mock.calls.at(-1)?.[0];
  expect(await turn.restore(file, { ...keep, saved })).toBe(true);
  expect(turn.files.inputs.map((f) => f.content)).toEqual(["42\n", "42\n"]);
  expect(turn.files.inputs[0].markdown).toBe(`${turn.files.inputs[0].path}.md`);
  expect(JSON.stringify(saved)).not.toContain("content");
});
