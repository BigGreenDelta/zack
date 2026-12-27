import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { readdir, readFile } from "node:fs/promises";
import { homedir, uptime } from "node:os";
import { dirname, join } from "node:path";
import type { LineFileSet } from "@zack/core/file-limit";
import type { LinePick, LineUsed } from "@zack/core/line-model";
import type { LineQuestion } from "@zack/core/line-question";
import { defaultLanguage, type Language } from "@zack/i18n";
import { profile, readJson } from "./client.ts";
import { chmod, mkdir, open, rename, rm } from "./home-fs.ts";
import type {
  GroupFolder,
  IncomingFile,
  KeptFile,
  MissingFile,
  SpoolFile,
} from "./line-files.ts";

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
  /** The previous listener also preserves the binding on restart. */
  questions?: Record<string, OpenQuestions>;
};
export type OpenQuestions = {
  list: LineQuestion[];
  /** Later questions came from the same turn, even after a restart. */
  private?: true;
  replies: LineMessage[][];
  ref: string;
  before: string[];
  sent?: { id: string; at?: string };
};
export type LineAttachment = IncomingFile & {
  kept?: KeptFile;
  id: string;
  part: string;
  kind: "photo" | "document";
};
export type LineMessage = LinePick & {
  id: string;
  text: string;
  at: string;
  replyTo: { id: string; text: string } | null;
  from?: "telegram" | "zack";
  chat?: "private";
  live?: true;
  excerpt?: string;
  fileText?: true;
  ownCommand?: true;
  pick?: true;
  thread?: string;
  linkId?: string;
  files?: LineAttachment[];
  expiresAt?: string;
  fileError?: string;
};
export type Queued = LineMessage & {
  /** Keep the notice if the replacement conversation is interrupted. */
  restarted?: true;
  /** Carried by the last reply until its turn is committed. */
  context?: OpenQuestions;
  /** The program can finish writing before we get its result. */
  questionTurn?: string;
  recovered?: LineQuestion[];
  /** IDs offered to a running program, for one retry after interruption. */
  offered?: string[][];
  /** Zack knows that we have it, so it does not come again. */
  confirmed: boolean;
  /** How often a run began. More than none after a start: it was cut off. */
  runs: number;
  /** A notice has already been queued for this wait, even after a restart. */
  notified?: boolean;
};
/** One part of an answer, on its way to Zack. */
export type Part = {
  ref: string;
  thread?: string;
  /** Older listeners only know this field. Keep scoped answers out of it. */
  text: string;
  replyTo?: string;
  resume?: boolean;
  format?: "md";
  question?: LineQuestion;
  used?: LineUsed;
  linkId?: string;
  scopedText?: string;
  private?: true;
  file?: SpoolFile;
  set?: LineFileSet;
  missing?: MissingFile[];
  noticeNumber?: number;
};
export type Place = { path: string; stamp: string };
export type Session = {
  id: string;
  started: boolean;
  place?: Place;
  /** This thread's conversation in the agent's folder while away. */
  homeId?: string;
  draft?: string;
  /** Last token totals reported for this Codex conversation. */
  total?: Pick<LineUsed, "in" | "cached" | "out">;
};
export type Remembered = LinePick & {
  folder: string;
  /** After a move the transcript still belongs to the original folder. */
  origin?: string;
  created: string;
  at: string;
  title?: string;
  terminal?: true;
  total?: Session["total"];
};

export type GroupQuestions = {
  run: string;
  list: LineQuestion[];
  replies: string[];
  // If the server replays this run, repeat the same card and attachments.
  prepared?: {
    text: string;
    restarted: boolean;
    files?: string[];
    notice?: string;
    joined?: string[];
  };
};

export type GroupSession = Pick<Session, "id" | "started"> & {
  reset?: true;
  questions?: GroupQuestions;
  /** Starts of one request, to give up when each of them was cut off. */
  tries?: { run: string; n: number };
};

export type LineData = {
  /** Names this listener to Zack across restarts. */
  instance: string;
  scope?: LineScope;
  /** The current program's main conversation, also read by older versions. */
  session: Session;
  program?: string;
  sessions: Record<string, Session>;
  groupFolders: Record<string, GroupFolder>;
  groups: Record<string, GroupSession>;
  projectRefs?: Record<string, { stamp: string; ref: string }>;
  library: Record<string, Remembered>;
  children: Record<string, Owner>;
  queue: Queued[];
  outbox: Part[];
  /** Ids only: an answered message that comes again is not run again. */
  done: string[];
  /** Of the person, for the listener's own sentences. */
  language: Language;
};

// Older listeners rewrite only the fields they know. Never put a topic in
// their queue, even between receiving it and confirming it to the server.
export type SavedLine = Partial<LineData> & {
  projectSessions?: Record<string, Session>;
  projectQuestions?: Record<string, OpenQuestions>;
  projectQueue?: [number, Queued][];
  threadQueue?: [number, Queued][];
  threadOutbox?: Part[];
};

function serialize(data: LineData) {
  const threadQueue: [number, Queued][] = [];
  // An older listener only knows the default working directory. It must
  // never resume a project there or run its waiting messages there.
  const projectQueue: [number, Queued][] = [];
  const projectSessions: Record<string, Session> = {};
  const sessions = { ...data.sessions };
  for (const [key, session] of Object.entries(sessions)) {
    const program = key.slice(0, key.lastIndexOf(":"));
    const record = data.library[`${program}:${session.id}`];
    if (!session.place && !record?.terminal && !record?.origin) continue;
    projectSessions[key] = session;
    delete sessions[key];
  }
  if (
    data.session.place ||
    data.library[`${data.program}:${data.session.id}`]?.origin ||
    data.library[`${data.program}:${data.session.id}`]?.terminal
  )
    projectSessions[""] = data.session;
  const queue = data.queue.filter((message, index) => {
    const key = message.thread ? `${data.program}:${message.thread}` : "";
    if (projectSessions[key]) projectQueue.push([index, message]);
    else if (message.thread) threadQueue.push([index, message]);
    else return true;
    return false;
  });
  let scope = data.scope;
  const projectQuestions: Record<string, OpenQuestions> = {};
  if (scope?.questions) {
    scope = { ...scope, questions: { ...scope.questions } };
    for (const [thread, value] of Object.entries(scope.questions ?? {})) {
      const key = thread ? `${data.program}:${thread}` : "";
      if (projectSessions[key]) {
        projectQuestions[thread] = value;
        if (scope.questions) delete scope.questions[thread];
      }
    }
  }
  return JSON.stringify({
    ...data,
    scope,
    projectQuestions,
    session: projectSessions[""] ? undefined : data.session,
    sessions,
    projectSessions,
    projectQueue,
    queue,
    threadQueue,
    outbox: data.outbox.filter((part) => !part.thread),
    threadOutbox: data.outbox.filter((part) => part.thread),
  });
}

export const newSession = (place?: Place): Session => ({
  id: randomUUID(),
  started: false,
  ...(place && { place }),
});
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
    let saved: SavedLine = {};
    try {
      saved = raw === null ? {} : JSON.parse(raw);
    } catch {
      // Starting empty could run a message twice: a person decides.
      throw new Error(
        `${path} cannot be read. Delete it to start without the messages in it.`,
      );
    }
    const queue = saved.queue ?? [];
    const extra = [...(saved.threadQueue ?? []), ...(saved.projectQueue ?? [])];
    for (const [index, message] of extra.sort(([a], [b]) => a - b))
      queue.splice(index, 0, message);
    const projects = saved.projectSessions ?? {};
    const main = projects[""];
    delete projects[""];
    if (
      saved.scope &&
      saved.projectQuestions &&
      Object.keys(saved.projectQuestions).length
    )
      saved.scope.questions = {
        ...saved.scope.questions,
        ...saved.projectQuestions,
      };
    const store = new LineStore(path, {
      instance: saved.instance ?? randomUUID(),
      scope: saved.scope,
      session: main ?? saved.session ?? newSession(),
      program:
        saved.program ?? (await readJson(join(home, "status.json")))?.program,
      sessions: { ...saved.sessions, ...projects },
      groups: saved.groups ?? {},
      groupFolders: saved.groupFolders ?? {},
      projectRefs: saved.projectRefs,
      library: saved.library ?? {},
      children: saved.children ?? {},
      queue,
      outbox: [...(saved.outbox ?? []), ...(saved.threadOutbox ?? [])],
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
    const text = serialize(this.data);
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

  async useProgram(program: string) {
    if (this.data.program === program) return;
    return this.change((data) => {
      if (data.program) {
        data.sessions[`${data.program}:`] = data.session;
        data.session = data.sessions[`${program}:`] ?? newSession();
        delete data.sessions[`${program}:`];
      }
      data.program = program;
    });
  }

  /** Save a new id with the attempt count before starting the program. */
  session(thread?: string) {
    const data = this.data;
    if (!thread) return data.session;
    const key = `${data.program}:${thread}`;
    data.sessions[key] ??= newSession();
    return data.sessions[key];
  }

  // Save the baseline before a thread lets go of a conversation.
  keepTotal(session: Session, program = this.data.program) {
    const record = this.data.library[`${program}:${session.id}`];
    if (record && session.total) record.total = session.total;
  }

  freshSession(thread?: string, keepPlace = true) {
    return this.change((data) => {
      cancelQuestions(data, thread);
      if (!thread) {
        this.keepTotal(data.session);
        data.session = keepPlace ? resetSession(data.session) : newSession();
      }
      for (const key of Object.keys(data.sessions))
        if (key.endsWith(`:${thread ?? ""}`)) {
          this.keepTotal(
            data.sessions[key],
            key.slice(0, key.lastIndexOf(":")),
          );
          const { place } = data.sessions[key];
          if (place && keepPlace)
            data.sessions[key] = resetSession(data.sessions[key]);
          else delete data.sessions[key];
        }
    });
  }
}

function resetSession(session: Session) {
  return { ...newSession(session.place), homeId: session.homeId };
}

export function cancelQuestions(data: LineData, thread?: string) {
  if (data.scope?.questions) delete data.scope.questions[thread ?? ""];
  data.outbox = data.outbox.filter(
    (part) => !part.question || part.thread !== thread,
  );
}

const bootedAt = () => Date.now() - uptime() * 1000;
type Owner = { pid: number; booted: number; startTicks?: string };

function startTicks(pid: number) {
  if (process.platform !== "linux") return;
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    // Field 22. The name in field 2 can contain spaces and parentheses.
    return stat.slice(stat.lastIndexOf(")") + 2).split(" ")[19];
  } catch {
    return;
  }
}
export const childOwner = (pid: number): Owner => ({
  pid,
  booted: bootedAt(),
  startTicks: startTicks(pid),
});

/** Is the listener that wrote this lock still there? */
export function ownerAlive(owner: Owner | null | undefined) {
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
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "EPERM") return false;
  }
  const actual = owner.startTicks && startTicks(owner.pid);
  return !actual || actual === owner.startTicks;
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
      await file.writeFile(JSON.stringify(childOwner(process.pid)));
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
