import { randomUUID } from "node:crypto";
import { readdir, readFile } from "node:fs/promises";
import { homedir, uptime } from "node:os";
import { dirname, join } from "node:path";
import { defaultLanguage, type Language } from "@zack/i18n";
import { profile, readJson } from "./client.ts";
import { chmod, mkdir, open, rename, rm } from "./home-fs.ts";
import type { IncomingFile, SpoolFile } from "./line-files.ts";

/** What `zack line` keeps on disk: 0600 files in a 0700 folder. */
export const lineHome = () =>
  join(
    process.env.XDG_STATE_HOME || join(homedir(), ".local", "state"),
    "zack",
    "line",
    profile(),
  );
/** The agent's own folder: the only one it reads and writes. */
export const defaultFolder = () => join(homedir(), "zack-line", profile());

export type LineScope = {
  server: string;
  personId: string;
  agentId: string;
  linkId: string | null;
};
export type LineAttachment = IncomingFile & {
  id: string;
  part: string;
  kind: "photo" | "document";
};
export type LineMessage = {
  id: string;
  text: string;
  at: string;
  replyTo: { id: string; text: string } | null;
  from?: "telegram" | "zack";
  thread?: string;
  linkId?: string;
  files?: LineAttachment[];
  expiresAt?: string;
  fileError?: string;
};
export type Queued = LineMessage & {
  /** Zack knows that we have it, so it does not come again. */
  confirmed: boolean;
  /** How often a run began. More than none after a start: it was cut off. */
  runs: number;
};
/** One part of an answer, on its way to Zack. */
export type Part = {
  ref: string;
  /** Older listeners only know this field. Keep scoped answers out of it. */
  text: string;
  replyTo?: string;
  resume?: boolean;
  format?: "md";
  linkId?: string;
  scopedText?: string;
  file?: SpoolFile;
  noticeNumber?: number;
};
export type LineData = {
  /** Names this listener to Zack across restarts. */
  instance: string;
  scope?: LineScope;
  session: { id: string; started: boolean };
  queue: Queued[];
  outbox: Part[];
  /** Ids only: an answered message that comes again is not run again. */
  done: string[];
  /** Of the person, for the listener's own sentences. */
  language: Language;
};

export const newSession = () => ({ id: randomUUID(), started: false });
const keptIds = 500;

/** Written to the disk itself before it counts: also after a power cut. */
async function writeDurably(path: string, text: string) {
  const temp = `${path}.${randomUUID()}.tmp`;
  try {
    const file = await open(temp, "wx", 0o600);
    try {
      await file.writeFile(text);
      await file.sync();
    } finally {
      await file.close();
    }
    await rename(temp, path);
  } finally {
    await rm(temp, { force: true });
  }
  // Windows cannot open a folder; its rename is journalled.
  const folder = await open(dirname(path), "r").catch(() => undefined);
  await folder?.sync().catch(() => undefined);
  await folder?.close();
}

export class LineStore {
  private saving: Promise<void> = Promise.resolve();
  private constructor(
    private readonly path: string,
    readonly data: LineData,
  ) {}

  static async open(home: string) {
    await mkdir(home, { recursive: true, mode: 0o700 });
    await chmod(home, 0o700);
    // The profile lock is held. A previous write may have died before rename.
    for (const name of await readdir(home)) {
      if (/^state\.json\.[0-9a-f-]{36}\.tmp$/.test(name))
        await rm(join(home, name), { force: true });
    }
    const path = join(home, "state.json");
    const raw = await readFile(path, "utf8").catch(
      (error: NodeJS.ErrnoException) => {
        if (error.code === "ENOENT") return null;
        throw error;
      },
    );
    let saved: Partial<LineData> = {};
    try {
      saved = raw === null ? {} : JSON.parse(raw);
    } catch {
      // Starting empty could run a message twice: a person decides.
      throw new Error(
        `${path} cannot be read. Delete it to start without the messages in it.`,
      );
    }
    const store = new LineStore(path, {
      instance: saved.instance ?? randomUUID(),
      scope: saved.scope,
      session: saved.session ?? newSession(),
      queue: saved.queue ?? [],
      outbox: saved.outbox ?? [],
      done: saved.done ?? [],
      language: saved.language ?? defaultLanguage,
    });
    await store.change(() => undefined);
    return store;
  }

  /** Changes the state and returns once it is on disk. */
  async change(edit: (data: LineData) => void) {
    edit(this.data);
    this.data.done = this.data.done.slice(-keptIds);
    const text = JSON.stringify(this.data);
    this.saving = this.saving
      .catch(() => undefined)
      .then(() => writeDurably(this.path, text));
    await this.saving;
  }

  saved() {
    return this.saving;
  }

  knows(id: string) {
    return (
      this.data.done.includes(id) || this.data.queue.some((m) => m.id === id)
    );
  }

  freshSession() {
    return this.change((data) => {
      data.session = newSession();
    });
  }
}

const bootedAt = () => Date.now() - uptime() * 1000;
type Owner = { pid: number; booted: number };

/** Is the listener that wrote this lock still there? */
export function ownerAlive(owner: Owner | null) {
  // After a restart of the computer or container a number is somebody else's.
  if (
    !owner ||
    !Number.isSafeInteger(owner.pid) ||
    owner.pid <= 0 ||
    owner.pid === process.pid ||
    Math.abs(owner.booted - bootedAt()) > 60_000
  )
    return false;
  try {
    process.kill(owner.pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === "EPERM";
  }
}
export const listenerAlive = async (home: string) =>
  ownerAlive(await readJson(join(home, "lock")));

/** One listener per profile: both would call themselves the same to Zack. */
export async function lockLine(home: string) {
  const path = join(home, "lock");
  await mkdir(home, { recursive: true, mode: 0o700 });
  for (let tries = 0; tries < 2; tries += 1) {
    try {
      const file = await open(path, "wx", 0o600);
      await file.writeFile(
        JSON.stringify({ pid: process.pid, booted: bootedAt() }),
      );
      await file.close();
      return () => rm(path, { force: true });
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
      if (await listenerAlive(home)) return null;
      await rm(path, { force: true });
    }
  }
  return null;
}
