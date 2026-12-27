import {
  appendFile,
  chmod,
  link,
  mkdir,
  mkdtemp,
  readFile,
  rename,
  symlink,
  truncate,
  unlink,
  utimes,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { listenerAsk, replyData } from "@zack/core/line-ask";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { TurnFiles } from "./line-files.ts";
import { transcript } from "./line-history.ts";
import { askInstruction, questionPrompts } from "./line-questions.ts";
import { lineSessions } from "./line-sessions.ts";
import { childOwner, type LineMessage, LineStore } from "./line-state.ts";
import {
  cutOffNote,
  instruction,
  plainPrompt,
  slashPrefix,
} from "./line-text.ts";

let root: string,
  home: string,
  config: string,
  folder: string,
  projects: string,
  project: string;
let store: LineStore;
let menu: ReturnType<typeof lineSessions>;
const query = (what: string, fields: object = {}) =>
  listenerAsk.parse({ kind: "ask", ask: crypto.randomUUID(), what, ...fields });
const ask = (what: string, fields?: object) => menu.ask(query(what, fields));
async function data(what: keyof typeof replyData, fields?: object) {
  const reply = await ask(what, fields);
  if (!reply.ok) throw new Error(reply.reason);
  return replyData[what].parse(reply.data);
}
const options = () => ({
  home,
  folder,
  store,
  projects,
  busy: () => false,
  running: () => 0,
});
const directory = (cwd: string) =>
  join(config, "projects", cwd.replace(/[^a-z0-9]/gi, "-"));
async function conversation(
  cwd = folder,
  text = "First prompt",
  extra: unknown[] = [],
) {
  const id = crypto.randomUUID();
  const dir = directory(cwd);
  await mkdir(dir, { recursive: true });
  const file = join(dir, `${id}.jsonl`);
  const rows = [
    { type: "user", cwd, sessionId: id, message: { content: text } },
    ...extra,
  ];
  await writeFile(file, rows.map((row) => JSON.stringify(row)).join("\n"));
  return { id, file };
}
beforeEach(async () => {
  root = await mkdtemp(join(tmpdir(), "line-menu-"));
  home = join(root, "state");
  folder = join(root, "agent");
  projects = join(root, "projects");
  project = join(projects, "sample");
  config = join(projects, ".claude");
  vi.stubEnv("HOME", root);
  vi.stubEnv("CLAUDE_CONFIG_DIR", config);
  vi.stubEnv("CODEX_HOME", join(projects, ".codex"));
  await mkdir(project, { recursive: true });
  await mkdir(folder);
  store = await LineStore.open(home);
  await store.useProgram("Claude Code");
  menu = lineSessions(options());
});
afterEach(() => vi.unstubAllEnvs());

it("paginates by modification time, prefers titles, tolerates huge and malformed records", async () => {
  for (let index = 0; index < 75; index++) {
    const { file } = await conversation(folder, `Example ${index}`);
    await utimes(file, index + 1, index + 1);
  }
  const { id, file } = await conversation(folder, "Heading", [
    { type: "summary", summary: "Summary" },
  ]);
  await truncate(file, 256 * 1024 * 1024);
  await appendFile(
    file,
    '\nnot json\n{"type":"custom-title","customTitle":"Named"}\n',
  );
  const first = await data("sessions", { page: 0 });
  expect(first).toMatchObject({
    page: 0,
    pages: 13,
    total: 76,
    folder: "agent",
  });
  expect("items" in first && first.items).toHaveLength(6);
  expect("items" in first && first.items[0]).toMatchObject({
    id,
    title: "Named",
  });
  expect(await data("sessions", { page: 500 })).toMatchObject({
    page: 12,
    items: [
      { title: "Example 3" },
      { title: "Example 2" },
      { title: "Example 1" },
      { title: "Example 0" },
    ],
  });
  const second = await conversation(folder, "Initial", [
    { type: "summary", summary: "Summary" },
  ]);
  expect(await transcript(folder, second.id)).toMatchObject({
    title: "Summary",
  });
});

it("reads only visible words and cuts the oldest text to fit an escaped reply", async () => {
  const text = "💬\n".repeat(45000);
  const { id } = await conversation(folder, "First", [
    {
      type: "assistant",
      message: {
        content: [
          { type: "thinking", text: "hidden" },
          { type: "tool_use", text: "hidden" },
        ],
      },
    },
    { type: "user", isMeta: true, message: { content: "hidden" } },
    {
      type: "user",
      message: { content: [{ type: "tool_result", content: "hidden" }] },
    },
    { type: "user", message: { content: text } },
    {
      type: "assistant",
      message: { content: [{ type: "text", text: "Last" }] },
    },
  ]);
  const result = await data("history", { session: id, count: 30 });
  expect(Buffer.byteLength(JSON.stringify(result))).toBeLessThan(65000);
  expect(result).toMatchObject({
    messages: [
      { from: "person", text: expect.stringMatching(/^\n?(💬\n)+$/u) },
      { from: "agent", text: "Last" },
    ],
  });
  expect(await data("history", { session: id, count: 1 })).toEqual({
    messages: [{ from: "agent", text: "Last" }],
  });
});

it("rejects path collisions, other ids, broken files, links and a replaced directory", async () => {
  const { file, id } = await conversation();
  const inside = directory(folder);
  const bad = () => join(inside, `${crypto.randomUUID()}.jsonl`);
  await writeFile(join(inside, "wrong.jsonl"), await readFile(file));
  await writeFile(bad(), "{");
  await writeFile(
    bad(),
    JSON.stringify({ type: "user", cwd: root, message: { content: "wrong" } }),
  );
  await writeFile(bad(), await readFile(file));
  await symlink(file, bad());
  const hard = bad();
  await link(file, hard);
  expect(await data("sessions", { page: 0 })).toMatchObject({ total: 0 });
  await unlink(hard);
  expect(await data("sessions", { page: 0 })).toMatchObject({ total: 1 });
  await data("open", { session: id });
  await rename(inside, join(root, "moved"));
  await symlink(join(root, "moved"), inside);
  await expect(menu.check(store.session(), true)).rejects.toThrow();
  for (const what of ["open", "history", "rename"])
    expect(await ask(what, { session: id, count: 1, title: "Edit" })).toEqual({
      ok: false,
      reason: "gone",
    });
  expect(await readFile(file, "utf8")).not.toContain("Edit");
  for (const name of [".", "..", "../sample", "/", "a\\b", "x\ny"])
    expect(() => query("folder", { name })).toThrow();
});

it("checks protected roots and folder replacement before another turn", async () => {
  await mkdir(config);
  await mkdir(join(projects, ".codex"));
  await symlink(root, join(projects, "link"));
  await mkdir(join(projects, "state"));
  await writeFile(join(project, "CLAUDE.md"), "Unused instructions");
  menu = lineSessions({ ...options(), home: join(projects, "state") });
  expect(await data("folders", { page: 0 })).toEqual({
    items: [{ name: "sample" }],
    page: 0,
    pages: 1,
  });
  expect(await ask("folder", { name: "link" })).toMatchObject({
    reason: "gone",
  });
  await data("folder", { name: "sample" });
  await store.freshSession();
  await rename(project, join(root, "saved"));
  await mkdir(project);
  await expect(menu.check(store.session())).rejects.toThrow();
  expect(await ask("status")).toMatchObject({ reason: "gone" });
});

it("keeps drafts and ownership across a restart and hides terminal sessions on request", async () => {
  const { id, file } = await conversation(project);
  await data("folder", { name: "sample", thread: "10" });
  await data("sessions", { page: 0, thread: "10" });
  expect(await data("open", { session: id, thread: "20" })).toMatchObject({
    folder: "sample",
    id,
  });
  expect(await data("sessions", { page: 0, thread: "10" })).toMatchObject({
    items: [{ id, thread: "20" }],
  });
  await data("rename", { thread: "20", title: 'A quoted "name"' });
  expect(
    JSON.parse((await readFile(file, "utf8")).trim().split("\n").at(-1) ?? ""),
  ).toEqual({
    type: "custom-title",
    customTitle: 'A quoted "name"',
    sessionId: id,
  });
  await data("open", { session: id, thread: "10" });
  expect(store.session("20").started).toBe(false);
  await data("rename", { thread: "20", title: "Next one" });
  store = await LineStore.open(home);
  menu = lineSessions({ ...options(), ownSessions: false });
  expect(await data("status", { thread: "20" })).toMatchObject({
    title: "Next one",
    folder: "sample",
  });
  expect(await data("sessions", { page: 0, thread: "10" })).toMatchObject({
    total: 0,
  });
  await expect(menu.check(store.session("10"))).rejects.toThrow();
  const own = await conversation(project);
  const session = store.session("20");
  session.started = true;
  session.id = own.id;
  menu.remember(session, own.id);
  await menu.applyTitle(session);
  expect(await data("sessions", { thread: "20", page: 0 })).toMatchObject({
    items: [{ id: own.id, title: "Next one", current: true }],
  });
  await store.freshSession("20");
  await data("folder", { name: "sample", thread: "30" });
  expect(store.session("30").id).toBe(own.id);
  await unlink(own.file);
  const before = structuredClone(store.data);
  expect(await ask("open", { session: own.id, thread: "40" })).toEqual({
    ok: false,
    reason: "gone",
  });
  expect(await ask("open", { session: own.id, thread: "30" })).toEqual({
    ok: false,
    reason: "gone",
  });
  expect(store.data).toEqual(before);
});

it("protects queued files and cancels both threads' questions on a move", async () => {
  const { id } = await conversation();
  await data("open", { session: id, thread: "7" });
  const question = { before: [], ref: "old.1", replies: [], list: [] };
  store.data.scope = {
    server: "test",
    personId: "one",
    agentId: "two",
    linkId: "three",
    questions: { "": question, "7": question, "8": question },
  };
  store.data.queue.push({
    thread: "7",
    id: "queued",
    at: "now",
    replyTo: null,
    text: "",
    files: [],
    fileError: "unavailable",
    confirmed: true,
    runs: 0,
  });
  expect(await ask("open", { session: id })).toMatchObject({ reason: "busy" });
  store.data.queue = [];
  await data("open", { session: id });
  expect(store.data.scope.questions).toEqual({ "8": question });
  expect(store.session("7").started).toBe(false);
  expect(store.session().id).toBe(id);
  menu = lineSessions({ ...options(), projects: undefined });
  expect(await data("sessions", { page: 0 })).toMatchObject({ total: 0 });
});

it("only reads Codex rollouts for recorded threads and keeps their names locally", async () => {
  await store.useProgram("Codex");
  menu = lineSessions(options());
  const date = new Date();
  const dir = join(
    root,
    "sessions",
    String(date.getFullYear()),
    String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0"),
  );
  vi.stubEnv("CODEX_HOME", root);
  await mkdir(dir, { recursive: true });
  const { id } = store.session();
  const file = join(dir, `rollout-example-${id}.jsonl`);
  await writeFile(
    file,
    [
      { type: "session_meta", payload: { id, cwd: folder } },
      {
        type: "event_msg",
        payload: { type: "user_message", message: "Example" },
      },
      {
        type: "event_msg",
        payload: { type: "agent_message", message: "Done" },
      },
    ]
      .map((row) => JSON.stringify(row))
      .join("\n"),
  );
  expect(await ask("open", { session: id })).toMatchObject({ reason: "gone" });
  menu.remember(store.session(), id);
  store.session().started = true;
  await data("rename", { title: "Local" });
  expect(await data("sessions", { page: 0 })).toMatchObject({
    items: [{ id, title: "Local" }],
  });
  expect(await data("history", { session: id, count: 1 })).toEqual({
    messages: [{ from: "agent", text: "Done" }],
  });
  expect(await readFile(file, "utf8")).not.toContain("Local");
});

it("lists a terminal session that went into a subfolder", async () => {
  const { id } = await conversation(folder, "Look into it", [
    {
      type: "assistant",
      cwd: join(folder, "src"),
      message: { content: [{ type: "text", text: "Done" }] },
    },
  ]);
  expect(await data("sessions", { page: 0 })).toMatchObject({
    items: [{ id, title: "Look into it" }],
  });
  expect(await data("open", { session: id })).toMatchObject({ id });
});

it("leaves the conversation of another thread there when a folder is chosen", async () => {
  await data("folder", { name: "sample", thread: "1" });
  const { id } = await conversation(project);
  const session = store.session("1");
  Object.assign(session, { id, started: true });
  menu.remember(session, id);
  await data("folder", { name: "sample", thread: "2" });
  expect(store.session("1").id).toBe(id);
  expect(store.session("2").started).toBe(false);
  await store.freshSession("1");
  await data("folder", { name: "sample", thread: "2" });
  expect(store.session("2").id).toBe(id);
});

it("keeps a name behind much chat and leaves out what the terminal wrote", async () => {
  const { id, file } = await conversation(
    folder,
    "<command-name>/model</command-name>",
    [{ type: "user", cwd: folder, message: { content: "Real question" } }],
  );
  const chat = `\n${JSON.stringify({ type: "assistant", cwd: folder, message: { content: [{ type: "text", text: "x".repeat(90_000) }] } })}\n`;
  expect(await data("open", { session: id })).toMatchObject({
    title: "Real question",
  });
  expect(await data("history", { session: id, count: 30 })).toEqual({
    messages: [{ from: "person", text: "Real question" }],
  });
  await data("rename", { session: id, title: "First name" });
  await appendFile(file, chat);
  await data("rename", { session: id, title: "Named here" });
  await appendFile(file, chat + chat);
  expect(await data("status")).toMatchObject({ title: "Named here" });
  await appendFile(
    file,
    '{"type":"custom-title","customTitle":"From the terminal"}\n',
  );
  expect(await data("status")).toMatchObject({ title: "From the terminal" });
});

it("shows the default again and does not call a moved Claude folder a lost conversation", async () => {
  const { id } = await conversation();
  const session = store.session();
  Object.assign(session, { id, started: true });
  menu.remember(session, id, { model: "large", effort: "high" });
  menu.remember(session, id, {});
  expect(JSON.stringify(await data("status"))).not.toContain("large");
  vi.stubEnv("CLAUDE_CONFIG_DIR", join(root, "elsewhere"));
  await expect(menu.check(session, true)).rejects.toThrow();
  expect(session.id).toBe(id);
});

it("finds a Codex thread from another time zone", async () => {
  await store.useProgram("Codex");
  menu = lineSessions(options());
  vi.stubEnv("CODEX_HOME", root);
  const when = new Date(Date.now() - 24 * 60 * 60_000);
  const dir = join(
    root,
    "sessions",
    String(when.getFullYear()),
    String(when.getMonth() + 1).padStart(2, "0"),
    String(when.getDate()).padStart(2, "0"),
  );
  await mkdir(dir, { recursive: true });
  const session = store.session();
  await writeFile(
    join(dir, `rollout-example-${session.id}.jsonl`),
    [
      { type: "session_meta", payload: { id: session.id, cwd: folder } },
      { type: "event_msg", payload: { type: "user_message", message: "Hi" } },
    ]
      .map((row) => JSON.stringify(row))
      .join("\n"),
  );
  menu.remember(session, session.id);
  session.started = true;
  expect(await menu.check(session, true)).toBeUndefined();
});

it("reserves different conversations when two topics choose the same folder together", async () => {
  await data("folder", { name: "sample" });
  const ids = [];
  for (let i = 0; i < 2; i++) {
    const { id } = await conversation(project);
    menu.remember(store.session(), id);
    ids.push(id);
  }
  await Promise.all(
    ["1", "2"].map((thread) => data("folder", { name: "sample", thread })),
  );
  expect([store.session("1").id, store.session("2").id].sort()).toEqual(
    ids.sort(),
  );
});

it("refuses an open while either thread is running", async () => {
  const { id } = await conversation();
  await data("open", { session: id, thread: "1" });
  for (const active of ["1", "2"]) {
    menu = lineSessions({ ...options(), busy: (thread) => thread === active });
    expect(await ask("open", { session: id, thread: "2" })).toMatchObject({
      reason: "busy",
    });
    expect(store.session("1").id).toBe(id);
  }
});

it("keeps an unreadable conversation and tries the same id after access returns", async () => {
  const { id, file } = await conversation();
  await data("open", { session: id });
  const session = store.session();
  await chmod(file, 0);
  try {
    await expect(menu.check(session, true)).rejects.toMatchObject({
      sentence: "listener.readFailed",
    });
    expect(store.session()).toMatchObject({ id, started: true });
  } finally {
    await chmod(file, 0o600);
  }
  expect(await menu.check(session, true)).toBeUndefined();
  expect(await data("status")).toMatchObject({ session: id });
});

it("hides dot folders and rejects a direct choice of one", async () => {
  await mkdir(join(projects, ".hidden"));
  expect(await data("folders", { page: 0 })).toMatchObject({
    items: [{ name: "sample" }],
  });
  expect(await ask("folder", { name: ".hidden" })).toMatchObject({
    reason: "gone",
  });
});

it("checks the exact file and original folder under shortened Claude names", async () => {
  const name = "x".repeat(218);
  const cwd = join(projects, name);
  await mkdir(cwd);
  await data("folder", { name });
  const prefix = cwd.replace(/[^a-z0-9]/gi, "-").slice(0, 200);
  const root = join(config, "projects");
  const dir = join(root, `${prefix}-a1b2c3`);
  const other = join(root, `${prefix}-d4e5f6`);
  await mkdir(dir, { recursive: true });
  await mkdir(other);
  const id = crypto.randomUUID();
  const wrong = crypto.randomUUID();
  const file = join(dir, `${id}.jsonl`);
  const row = (cwd: string) =>
    JSON.stringify({ type: "user", cwd, message: { content: "First" } });
  await writeFile(file, row(cwd));
  await writeFile(join(other, `${wrong}.jsonl`), row(`${cwd}b`));
  await writeFile(join(other, `copy-${id}.jsonl`), row(cwd));
  expect(await data("sessions", { page: 0 })).toMatchObject({
    total: 1,
    items: [{ id }],
  });
  expect(await ask("open", { session: wrong })).toMatchObject({
    reason: "gone",
  });
  await data("open", { session: id });
  await data("rename", { title: "Chosen" });
  expect(await readFile(file, "utf8")).toContain("Chosen");
  expect(await menu.check(store.session(), true)).toBeUndefined();
  await unlink(file);
  expect(await menu.check(store.session(), true)).toBe("missing");
});

it("does not give up a packed Codex rollout", async () => {
  await store.useProgram("Codex");
  menu = lineSessions(options());
  vi.stubEnv("CODEX_HOME", root);
  const session = store.session();
  const date = new Date();
  const dir = join(
    root,
    "sessions",
    String(date.getFullYear()),
    String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0"),
  );
  await mkdir(dir, { recursive: true });
  await writeFile(join(dir, `rollout-example-${session.id}.jsonl.zst`), "");
  menu.remember(session, session.id);
  session.started = true;
  await expect(menu.check(session, true)).rejects.toMatchObject({
    sentence: "listener.readFailed",
  });
});

it("returns each topic and the main chat to their own conversation after a restart", async () => {
  const name = "Agent's own folder";
  const main = await conversation();
  const topic = await conversation();
  for (const [thread, { id }] of [
    [undefined, main],
    ["7", topic],
  ] as const) {
    const session = store.session(thread);
    Object.assign(session, { id, started: true });
    menu.remember(session, id);
    await data("folder", { thread, name: "sample" });
    await store.freshSession(thread);
  }
  store = await LineStore.open(home);
  menu = lineSessions(options());
  for (const [thread, { id }] of [
    [undefined, main],
    ["7", topic],
  ] as const) {
    expect(await data("folders", { thread, page: 0 })).toMatchObject({
      items: [{ name }, { name: "sample", current: true }],
    });
    expect(await data("folder", { thread, name })).toEqual({ name });
    expect(await data("status", { thread })).toMatchObject({
      session: id,
      folder: "agent",
    });
    expect(await data("folders", { thread, page: 0 })).toMatchObject({
      items: [{ name: "sample" }],
    });
    expect(await ask("folder", { thread, name })).toMatchObject({
      reason: "gone",
    });
  }
});

it("returns home without taking a conversation explicitly moved to another topic", async () => {
  const { id } = await conversation();
  await data("open", { session: id });
  await data("folder", { name: "sample" });
  await data("open", { thread: "3", session: id });
  expect(store.session().homeId).toBeUndefined();
  // A stale return reference can still be present in older state.
  store.session().homeId = id;
  await data("folder", { name: "Agent's own folder" });
  expect(store.session("3").id).toBe(id);
  expect(store.session().started).toBe(false);
  expect(store.session().place).toBeUndefined();
});

it("keeps the localized home row distinct from real folders and inside the page limit", async () => {
  store.data.language = "de";
  const label = "Eigener Ordner des Agenten";
  await mkdir(join(projects, label));
  for (let n = 0; n < 18; n++) await mkdir(join(projects, `test${n}`));
  await data("folder", { name: "sample" });
  const page = await data("folders", { page: 0 });
  expect(page).toMatchObject({ pages: 2, page: 0 });
  expect("items" in page && page.items).toHaveLength(20);
  expect("items" in page && page.items[0]).toEqual({ name: `${label} (2)` });
  await data("folder", { name: label });
  expect(store.session().place?.path).toBe(join(projects, label));
  await data("folder", { name: `${label} (2)` });
  expect(store.session().place).toBeUndefined();
});

it("keeps a conversation that began with a command or a very long message", async () => {
  const rows = [
    {
      type: "assistant",
      cwd: folder,
      message: { content: "x".repeat(90_000) },
    },
  ];
  for (const text of [
    "<command-name>/context</command-name>",
    "word ".repeat(15_000),
    "word ".repeat(60_000),
  ]) {
    const { id } = await conversation(folder, text, [...rows, ...rows]);
    const session = store.session();
    Object.assign(session, { id, started: true });
    menu.remember(session, id);
    expect(await menu.check(session, true)).toBeUndefined();
    expect(await data("status")).toMatchObject({ session: id });
  }
});

it("reads the messages Codex stores as completed items, also behind a long start", async () => {
  await store.useProgram("Codex");
  menu = lineSessions(options());
  const session = store.session();
  const date = new Date();
  const dir = join(
    projects,
    ".codex",
    "sessions",
    String(date.getFullYear()),
    String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0"),
  );
  await mkdir(dir, { recursive: true });
  const said = (type: string, text: string) => ({
    type: "event_msg",
    payload: {
      type: "item_completed",
      item: {
        type,
        content: [{ type: type === "UserMessage" ? "text" : "Text", text }],
      },
    },
  });
  const other = (size: number) => ({
    type: "response_item",
    payload: { type: "message", content: "x".repeat(size) },
  });
  await writeFile(
    join(dir, `rollout-example-${session.id}.jsonl`),
    [
      { type: "session_meta", payload: { id: session.id, cwd: folder } },
      other(80_000),
      // A personal turn carries the listener's instructions in the prompt.
      said("UserMessage", `${instruction(true, true)}\n\nQuestion`),
      said("AgentMessage", "Answer"),
      other(150_000),
    ]
      .map((row) => JSON.stringify(row))
      .join("\n"),
  );
  menu.remember(session, session.id);
  session.started = true;
  expect(await menu.check(session, true)).toBeUndefined();
  expect(await data("status")).toMatchObject({ title: "Question" });
  expect(await data("history", { session: session.id, count: 5 })).toEqual({
    messages: [
      { from: "person", text: "Question" },
      { from: "agent", text: "Answer" },
    ],
  });
});

it("shows a message without what the listener added to it", async () => {
  const files: TurnFiles = {
    inputs: [],
    images: [],
    manifest: "turn-1/file.json",
  };
  const prompt = `${cutOffNote}\n\n${plainPrompt({ text: "My words" } as LineMessage, files)}\n\n${askInstruction("turn-1/ask.json")}`;
  const { id } = await conversation(folder, prompt);
  expect(await data("open", { session: id })).toMatchObject({
    title: "My words",
  });
  expect(await data("history", { session: id, count: 5 })).toEqual({
    messages: [{ from: "person", text: "My words" }],
  });
});

it("leaves the line about a voice message out of a title only", async () => {
  const note =
    "[Voice message, 0:07. Transcribed by the bot with example-model on its own speech server. Words can be misheard.]";
  for (const [prompt, title] of [
    [`${note}\nCall Bob`, "Call Bob"],
    [`${note}\n\nCall Bob`, "Call Bob"],
    [`> Who?\n\n${note}\n\nCall Bob`, "> Who?\n\nCall Bob"],
    [`${cutOffNote}\n\n${note}\nCall Bob`, "Call Bob"],
    [`> Who?\n\n${note}\nCall Bob`, "> Who?\n\nCall Bob"],
    [`Read this:\n${note}`, `Read this:\n${note}`.slice(0, 60)],
  ]) {
    const { id } = await conversation(folder, prompt);
    const shown = await transcript(folder, id, { count: 1 });
    expect(shown?.title).toBe(title);
    expect(shown?.messages[0].text).toContain(note);
  }
});

it("shows a message with a leading slash as the person wrote it", async () => {
  const { id } = await conversation(folder, `${slashPrefix}/etc/hosts?`);
  expect(await data("open", { session: id })).toMatchObject({
    title: "/etc/hosts?",
  });
});

it("cuts what the listener added behind a text that ends with a line break", async () => {
  const files: TurnFiles = {
    inputs: [],
    images: [],
    manifest: "turn-sample/send.json",
  };
  for (const text of ["First\n", "First\n\n\n", "Sent by Tom:\n> First\n"]) {
    const { id } = await conversation(
      folder,
      `${plainPrompt({ text } as LineMessage, files)}\n\n${askInstruction("turn-sample/questions.json")}`,
    );
    const shown = await transcript(folder, id, { count: 1 });
    expect(shown?.messages[0].text.trimEnd()).toBe(text.trimEnd());
    expect(shown?.title).toBe(text.trim());
  }
});

it("leaves only the answers in a prompt with questions, kept files and a converted copy", async () => {
  const files: TurnFiles = {
    manifest: "turn-1/send.json",
    images: [],
    inputs: [false, true].map((forwarded) => ({
      forwarded,
      caption: "private\ncaption",
      name: "private.pdf",
      path: ".telegram-inbox/1/private.pdf",
      markdown: ".telegram-inbox/1/private.md",
      size: 10,
      mime: "application/pdf",
    })),
  };
  const file = plainPrompt({ text: "" } as LineMessage, files, false);
  const answer = plainPrompt({ text: "Tomorrow" } as LineMessage, {
    ...files,
    inputs: [],
  });
  const { id } = await conversation(folder, file, [
    {
      type: "user",
      message: {
        content: [
          "> Which?",
          file,
          "> Where?\n> A or B",
          "B",
          "> When?",
          answer,
        ].join("\n\n"),
      },
    },
  ]);
  expect(await data("open", { session: id })).toMatchObject({
    title: "B\n\nTomorrow",
  });
  expect(await data("history", { session: id, count: 5 })).toEqual({
    messages: [{ from: "person", text: "B\n\nTomorrow" }],
  });
});

it("reads earlier single-file prompts and keeps later messages in the same turn", async () => {
  const old = `To attach one file to this answer, write only {"path":"report.pdf"} with the file's relative path to turn-1/send.json. Otherwise leave that manifest absent. Never reuse a previous manifest.`;
  const end =
    "This turn folder is deleted after your answer. Keep anything you need elsewhere in your work folder.";
  const { id } = await conversation(
    folder,
    ["First", old, end, "Second", old, end].join("\n\n"),
  );
  expect(await data("history", { session: id, count: 5 })).toEqual({
    messages: [{ from: "person", text: "First\n\nSecond" }],
  });
});

it.each(["Claude Code", "Codex"])(
  "resumes %s with unknown rows but refuses another id or folder",
  async (program) => {
    await store.useProgram(program);
    menu = lineSessions(options());
    const session = store.session();
    const { id } = session;
    const codex = program === "Codex";
    const date = new Date();
    const dir = codex
      ? join(
          projects,
          ".codex",
          "sessions",
          String(date.getFullYear()),
          String(date.getMonth() + 1).padStart(2, "0"),
          String(date.getDate()).padStart(2, "0"),
        )
      : directory(folder);
    await mkdir(dir, { recursive: true });
    const file = join(dir, codex ? `rollout-test-${id}.jsonl` : `${id}.jsonl`);
    menu.remember(session, id);
    session.started = true;
    const unknown = JSON.stringify({ type: "future", data: ["unknown"] });
    for (const text of ["", "unfinished", `${unknown}\n${unknown}\n`]) {
      await writeFile(file, text);
      expect(await menu.check(session, true)).toBeUndefined();
      expect(await data("sessions", { page: 0 })).toMatchObject({ total: 0 });
      expect(await ask("history", { session: id, count: 1 })).toMatchObject({
        reason: "gone",
      });
    }
    for (const [sessionId, cwd] of [
      [crypto.randomUUID(), folder],
      [id, project],
    ]) {
      const row = codex
        ? { type: "session_meta", payload: { id: sessionId, cwd } }
        : { type: "user", sessionId, cwd };
      await writeFile(file, JSON.stringify(row));
      await expect(menu.check(session, true)).rejects.toMatchObject({
        sentence: "listener.readFailed",
      });
    }
    await unlink(file);
    expect(await menu.check(session, true)).toBe("missing");
  },
);

it("skips a project conversation still in use by a surviving child", async () => {
  await data("folder", { name: "sample" });
  const { id } = await conversation(project);
  menu.remember(store.session(), id);
  store.data.children[id] = childOwner(process.ppid);
  await data("folder", { name: "sample", thread: "2" });
  expect(store.session("2").started).toBe(false);
  delete store.data.children[id];
  await data("folder", { name: "sample", thread: "2" });
  expect(store.session("2").id).toBe(id);
});

it("never infers the original folder from a message after a gap", async () => {
  const { id, file } = await conversation();
  await writeFile(
    file,
    JSON.stringify({ type: "user", message: { content: "First" } }),
  );
  await truncate(file, 10 * 1024 * 1024);
  await appendFile(
    file,
    `\n${JSON.stringify({ type: "user", cwd: folder, message: { content: "Last" } })}\n`,
  );
  expect(await data("sessions", { page: 0 })).toMatchObject({ total: 0 });
  expect(await ask("history", { session: id, count: 5 })).toMatchObject({
    reason: "gone",
  });
});

it("keeps the conversation when the Codex sessions directory is missing", async () => {
  await store.useProgram("Codex");
  menu = lineSessions(options());
  const session = store.session();
  session.started = true;
  menu.remember(session, session.id);
  await expect(menu.check(session, true)).rejects.toMatchObject({
    sentence: "listener.readFailed",
  });
});

it("offers the way home when the project root cannot be read", async () => {
  await data("folder", { name: "sample" });
  await chmod(projects, 0o100);
  try {
    expect(await data("folders", { page: 0 })).toMatchObject({
      items: [{ name: "Agent's own folder" }],
    });
    await data("folder", { name: "Agent's own folder" });
    expect(store.session().place).toBeUndefined();
  } finally {
    await chmod(projects, 0o700);
  }
});

it("shows the answer without quoted choices even when files are disabled", async () => {
  const question = {
    prompt: "When?",
    options: [{ label: "Now" }, { label: "Later" }],
  };
  const prior = { id: "one", text: "", at: "now", replyTo: null, files: [] };
  const prompts = await questionPrompts(
    {
      ref: "one.1",
      before: [],
      list: [question, question],
      replies: [[prior]],
    },
    undefined,
    async () => "Files unavailable.",
  );
  const { id } = await conversation(
    folder,
    [prompts.at(-1), "Later"].join("\n\n"),
    [{ type: "user", message: { content: [...prompts, "Now"].join("\n\n") } }],
  );
  expect(await data("history", { session: id, count: 5 })).toEqual({
    messages: [
      { from: "person", text: "Later" },
      { from: "person", text: "Now" },
    ],
  });
});

async function browse(parent?: string, thread?: string, page = 0) {
  return replyData.projects.parse(
    await data("projects", { parent, thread, page }),
  );
}

it("offers one private level at a time with stable refs and no paths", async () => {
  const nested = join(project, "two words");
  await mkdir(nested);
  for (const name of [
    ".private",
    "node_modules",
    "target",
    "build",
    "dist",
    "vendor",
  ])
    await mkdir(join(project, name));
  await symlink(folder, join(project, "outside"));
  await symlink(nested, join(project, "alias"));
  await mkdir(join(project, "state"));
  menu = lineSessions({ ...options(), home: join(project, "state") });
  // A parent that can reach listener state is protected too.
  expect((await browse()).items).toMatchObject([{ own: true, current: true }]);
  menu = lineSessions(options());
  const first = await browse();
  expect(first.items).toMatchObject([
    { own: true, current: true },
    { name: "sample" },
  ]);
  const [own, parent] = first.items;
  expect(first.selected?.ref).toBe(own.ref);
  const children = await browse(parent.ref);
  expect(children.items.map((row) => row.name)).toEqual(["state", "two words"]);
  expect(JSON.stringify([first, children])).not.toContain(root);
  expect(await ask("projects", { parent: own.ref, page: 0 })).toEqual({
    ok: false,
    reason: "folder",
  });
  expect(() => query("projects", { parent: nested, page: 0 })).toThrow();
  store = await LineStore.open(home);
  menu = lineSessions(options());
  expect(await browse(parent.ref)).toEqual(children);
  expect(await browse()).toEqual(first);
  await rename(project, join(root, "moved"));
  await mkdir(project);
  expect(await ask("projects", { parent: parent.ref, page: 0 })).toMatchObject({
    reason: "folder",
  });
  expect((await browse()).items[1].ref).not.toBe(parent.ref);
  menu = lineSessions({ ...options(), projects: undefined });
  expect(await ask("projects", { page: 0 })).toMatchObject({
    reason: "folder",
  });
});

it("bounds private folder scans, pages and depth", async () => {
  for (let i = 0; i < 260; i++) await mkdir(join(project, String(i)));
  let parent = (await browse()).items[1].ref;
  expect(await browse(parent, undefined, 999)).toMatchObject({
    page: 12,
    pages: 13,
    truncated: true,
  });
  expect((await browse(parent)).items).toHaveLength(20);
  let path = join(projects, "deep");
  await mkdir(path);
  parent = (await browse()).items[1].ref;
  for (let i = 1; i <= 12; i++) {
    path = join(path, "next");
    await mkdir(path);
    const { items } = await browse(parent);
    if (i === 12) expect(items).toEqual([]);
    else parent = items[0].ref;
  }
});

it("binds only an empty topic, once, without picking a previous conversation", async () => {
  await data("folder", { name: "sample" });
  const { id } = await conversation(project);
  menu.remember(store.session(), id);
  const thread = "17";
  const [own, row] = (await browse()).items;
  expect(() => query("bind", { ref: row.ref })).toThrow();
  expect(await ask("bind", { thread, ref: crypto.randomUUID() })).toMatchObject(
    { reason: "folder" },
  );
  menu = lineSessions({ ...options(), busy: () => true });
  expect(await ask("bind", { thread, ref: row.ref })).toMatchObject({
    reason: "busy",
  });
  expect(store.data.sessions).toEqual({});
  menu = lineSessions(options());
  const bind = () => data("bind", { thread, ref: row.ref });
  expect(await Promise.all([bind(), bind()])).toEqual(
    [row, row].map(({ name, ref }) => ({ name, ref })),
  );
  expect(store.session(thread).id).not.toBe(id);
  const fresh = store.session(thread);
  expect(fresh.started).toBe(false);
  expect(fresh.place?.path).toBe(project);
  Object.assign(fresh, { id, started: true });
  await store.change(() => undefined);
  store = await LineStore.open(home);
  menu = lineSessions(options());
  const before = structuredClone(store.data);
  await bind();
  expect(await ask("bind", { thread, ref: own.ref })).toMatchObject({
    reason: "busy",
  });
  expect(store.data).toEqual(before);
  expect((await browse(undefined, thread)).selected?.ref).toBe(row.ref);
});

const every = async (fields: object = {}) =>
  replyData.sessions.parse(
    await data("sessions", { page: 0, all: true, ...fields }),
  );
const refs = async () => {
  const [own, ...rest] = (await browse()).items;
  return {
    own: own.ref,
    of: (name: string) => rest.find((r) => r.name === name)?.ref,
  };
};

it("keeps a topic's conversation when its folder changes, also after a restart", async () => {
  const thread = "21";
  const { id, file } = await conversation(folder, "Began at home");
  const session = store.session(thread);
  menu.remember(session, id);
  Object.assign(session, { id, started: true });
  const { own, of } = await refs();
  const go = (ref?: string) => data("project", { thread, ref });
  // A conversation that is already there stays with whoever has it.
  const there = await conversation(project);
  menu.remember({ ...session, place: { path: project, stamp: "" } }, there.id);
  expect(await menu.resumePath(session)).toBeUndefined();
  menu = lineSessions({ ...options(), busy: () => true });
  expect(await ask("project", { thread, ref: of("sample") })).toMatchObject({
    reason: "busy",
  });
  menu = lineSessions(options());
  expect(await go(of("sample"))).toEqual({
    name: "sample",
    ref: of("sample"),
    kept: true,
  });
  store = await LineStore.open(home);
  menu = lineSessions(options());
  const moved = store.session(thread);
  expect(moved).toMatchObject({ id, started: true, place: { path: project } });
  expect(await menu.check(moved, true)).toBeUndefined();
  expect(await menu.resumePath(moved)).toBe(file);
  const before = structuredClone(store.data);
  expect(await go(of("sample"))).toMatchObject({ kept: true });
  expect(store.data).toEqual(before);
  menu.remember(moved, id);
  expect(await data("status", { thread })).toMatchObject({
    folder: "sample",
    title: "Began at home",
  });
  const listed = async (where?: string) =>
    (
      (await data("sessions", { page: 0, thread: where })) as {
        items: { id: string }[];
      }
    ).items.map((item) => item.id);
  expect(await listed(thread)).toContain(id);
  expect(await listed()).not.toContain(id);
  await data("rename", { thread, title: "Named" });
  expect(await readFile(file, "utf8")).toContain("Named");
  expect(await go(own)).toMatchObject({ own: true, kept: true });
  expect(await menu.resumePath(store.session(thread))).toBeUndefined();
  // It can still quote the project. An older listener must not run it.
  const saved = JSON.parse(await readFile(join(home, "state.json"), "utf8"));
  expect(Object.keys(saved.projectSessions)).toEqual([`Claude Code:${thread}`]);
  await unlink(file);
  await go(of("sample"));
  expect(await menu.check(store.session(thread), true)).toBe("missing");
});

it("lists the sessions of every folder and opens each in its own", async () => {
  const other = join(projects, "other", "inner");
  await mkdir(other, { recursive: true });
  const at = async (path: string, text: string) => {
    const made = await conversation(path, text);
    menu.remember(
      {
        id: made.id,
        started: true,
        ...(path !== folder && { place: { path, stamp: "" } }),
      },
      made.id,
    );
    return made.id;
  };
  const home1 = await at(folder, "Home");
  const one = await at(project, "One");
  const two = await at(other, "Two");
  const terminal = (await conversation(folder, "Terminal")).id;
  // Without the mark the list is as it was.
  const plain = (await data("sessions", { page: 0 })) as { items: object[] };
  expect(plain.items).toHaveLength(2);
  expect(plain.items.some((item) => "folder" in item || "ref" in item)).toBe(
    false,
  );
  const { own, of } = await refs();
  const rows = async () =>
    Object.fromEntries(
      (await every()).items.map(({ id, at: _at, title: _title, ...row }) => [
        id,
        row,
      ]),
    );
  const label = { folder: "Agent's own folder", ref: own, own: true };
  const first = await rows();
  expect(first).toEqual({
    [home1]: label,
    [terminal]: label,
    [one]: { folder: "sample", ref: of("sample") },
    [two]: { folder: "inner", ref: expect.any(String) },
  });
  expect(JSON.stringify(await every())).not.toContain(root);
  const open = (session: string, fields: object = {}) =>
    ask("open", { session, all: true, ...fields });
  // The main chat already has a folder and a conversation.
  expect(await open(home1)).toMatchObject({ ok: true });
  expect(await open(two)).toMatchObject({ data: { folder: "inner" } });
  expect(store.session().place?.path).toBe(other);
  expect(await ask("open", { session: one })).toMatchObject({ reason: "gone" });
  expect(
    await data("history", { session: one, count: 1, all: true }),
  ).toMatchObject({
    messages: [{ text: "One" }],
  });
  expect(await open(one, { thread: "5" })).toMatchObject({ ok: true });
  expect(store.session("5")).toMatchObject({
    id: one,
    place: { path: project },
  });
  // A folder that is gone is named. Nothing moves until the person says so.
  await rename(join(projects, "other"), join(root, "away"));
  expect((await rows())[two]).toEqual({
    folder: "inner",
    missing: true,
    current: true,
  });
  const before = structuredClone(store.data);
  for (const [what, fields] of [
    ["open", { session: two }],
    ["status", {}],
  ] as const)
    expect(await ask(what, { ...fields, all: true })).toEqual({
      ok: false,
      reason: "folder",
    });
  expect(await ask("status")).toMatchObject({ reason: "gone" });
  expect(await browse()).toMatchObject({ missing: true });
  expect(store.data).toEqual(before);
  await expect(menu.check(store.session(), true)).rejects.toThrow();
  expect(await open(two, { own: true })).toMatchObject({
    data: { id: two, folder: "agent" },
  });
  expect(store.session().place).toBeUndefined();
  expect(await menu.check(store.session(), true)).toBeUndefined();
  expect((await rows())[two]).toMatchObject({ own: true, current: true });
});

it("moves a topic out of a folder that is gone with its conversation", async () => {
  const thread = "6";
  const { own, of } = await refs();
  await data("bind", { thread, ref: of("sample") });
  const { id, file } = await conversation(project, "Began here");
  const session = store.session(thread);
  menu.remember(session, id);
  Object.assign(session, { id, started: true });
  await rename(project, join(root, "away"));
  expect(await ask("project", { thread, ref: of("sample") })).toMatchObject({
    reason: "folder",
  });
  await expect(menu.check(session, true)).rejects.toThrow();
  expect(await data("project", { thread, ref: own })).toMatchObject({
    kept: true,
  });
  expect(await menu.check(session, true)).toBeUndefined();
  expect(await menu.resumePath(session)).toBe(file);
});

it("picks up a folder made anew under the same name", async () => {
  await data("folder", { name: "sample" });
  const { id } = await conversation(project);
  menu.remember(store.session(), id);
  Object.assign(store.session(), { id, started: true });
  await rename(project, join(root, "away"));
  await mkdir(project);
  await expect(menu.check(store.session())).rejects.toThrow();
  await data("folder", { name: "sample" });
  expect(store.session().id).toBe(id);
  expect(await menu.check(store.session())).toBeUndefined();
});

it("keeps a moved Codex thread with the folder its rollout names", async () => {
  await store.useProgram("Codex");
  menu = lineSessions(options());
  vi.stubEnv("CODEX_HOME", join(root, "codex"));
  const now = new Date();
  const dir = join(
    root,
    "codex",
    "sessions",
    String(now.getFullYear()),
    String(now.getMonth() + 1).padStart(2, "0"),
    String(now.getDate()).padStart(2, "0"),
  );
  await mkdir(dir, { recursive: true });
  const thread = "8";
  const session = store.session(thread);
  await writeFile(
    join(dir, `rollout-example-${session.id}.jsonl`),
    [
      { type: "session_meta", payload: { id: session.id, cwd: folder } },
      {
        type: "event_msg",
        payload: { type: "user_message", message: "Example" },
      },
    ]
      .map((row) => JSON.stringify(row))
      .join("\n"),
  );
  menu.remember(session, session.id);
  session.started = true;
  const { of } = await refs();
  expect(await data("project", { thread, ref: of("sample") })).toMatchObject({
    kept: true,
  });
  expect(await menu.check(session, true)).toBeUndefined();
  expect(await menu.resumePath(session)).toBeUndefined();
  expect(await data("status", { thread })).toMatchObject({ title: "Example" });
});

it("reads only the latest of very many sessions of all folders", async () => {
  for (let n = 0; n < 260; n++) {
    const { id } = await conversation(project, String(n));
    menu.remember(
      { id, started: true, place: { path: project, stamp: "" } },
      id,
    );
    store.data.library[`Claude Code:${id}`].at = new Date(n).toISOString();
  }
  expect(await every()).toMatchObject({ total: 256, pages: 43 });
});

it("leaves a project whose parent became a link out of the root", async () => {
  const inner = join(project, "inner");
  await mkdir(inner);
  const { of } = await refs();
  const [{ ref }] = (await browse(of("sample"))).items;
  await data("bind", { thread: "9", ref });
  expect(await menu.check(store.session("9"))).toBeUndefined();
  await rename(project, join(root, "away"));
  await symlink(join(root, "away"), project);
  await expect(menu.check(store.session("9"))).rejects.toThrow();
  expect(await ask("project", { ref })).toMatchObject({ reason: "folder" });
  expect((await browse()).items).toHaveLength(1);
});

it("takes a conversation out of a lost folder with its transcript and totals", async () => {
  const thread = "6";
  const { of } = await refs();
  await data("bind", { thread, ref: of("sample") });
  const session = store.session(thread);
  const { id } = await conversation(project, "Began here");
  menu.remember(session, id);
  const total = { in: 9, cached: 0, out: 3 };
  Object.assign(session, { id, started: true, total });
  const terminal = await conversation(project, "Terminal");
  await every({ thread });
  await rename(project, join(root, "away"));
  const open = (fields: object) =>
    data("open", { all: true, own: true, ...fields });
  await open({ thread, session: id });
  expect(store.session(thread)).toMatchObject({ id, total });
  await open({ thread: "7", session: terminal.id });
  expect(await menu.check(store.session("7"), true)).toBeUndefined();
  expect(await menu.resumePath(store.session("7"))).toBe(terminal.file);
  await unlink(terminal.file);
  await expect(menu.resumePath(store.session("7"))).rejects.toThrow();
});

it("closes the open question of a topic that moves and says when nothing is kept", async () => {
  const thread = "6";
  const { of } = await refs();
  const { id } = await conversation();
  for (const key of ["", thread]) {
    const session = store.session(key);
    menu.remember(session, session.id);
    session.started = true;
  }
  Object.assign(store.session(), { id });
  store.data.scope = {
    questions: { [thread]: { list: [], replies: [] } },
  } as unknown as typeof store.data.scope;
  expect(await data("project", { thread, ref: of("sample") })).toMatchObject({
    kept: true,
  });
  expect(store.data.scope?.questions).toEqual({});
  const row = await data("project", { ref: of("sample") });
  expect(row).not.toHaveProperty("kept");
});
