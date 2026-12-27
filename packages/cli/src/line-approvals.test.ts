import { mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { expect, it, vi } from "vitest";
import {
  approvalCard,
  claudePermissions,
  lineApprovals,
  type Verdict,
} from "./line-approvals.ts";

const folder = join(homedir(), "work", "Sample");
const card = (tool: string, input: Record<string, unknown>) =>
  approvalCard(tool, input, folder);

it("shows the call with its secrets hidden and no full path of the folder", () => {
  expect(card("Bash", { command: "make test", description: "Safe" })).toEqual({
    tool: "Bash",
    text: "make test",
  });
  expect(
    card("Bash", {
      command: `cd ${folder} && rm -r ${folder}/out ${folder}s ${homedir()}/x`,
    })?.text,
  ).toBe("cd \u2026/Sample && rm -r \u2026/Sample/out ~/work/Samples ~/x");
  const key = "sk-invented12345";
  for (const [command, text] of [
    [`export API_KEY=${key}\nmake`, "export API_KEY=***\nmake"],
    [`tool --password \\\n  ${key}`, "tool --password ***"],
    [`echo ${key} | tool login --password-stdin\nls`, "***\nls"],
    [
      `curl https://me:${key}@example.test/a`,
      "curl https://***@example.test/a",
    ],
    [`send ${key}`, "send ***"],
    [
      `cat <<E\n-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----\nE`,
      "cat <<E\n***\nE",
    ],
  ])
    expect(card("Bash", { command })).toEqual({
      tool: "Bash",
      text,
      partial: true,
    });
  // Nothing can hide behind blank lines, marks that turn the text or its end.
  const long = card("Bash", { command: `ls\n\n\n\u202ea${"b".repeat(2000)}` });
  expect(long).toMatchObject({ partial: true });
  expect(long?.text).toMatch(/^ls\n ab+$/);
  expect(long?.text).toHaveLength(1000);
  expect(
    card("Bash", { command: "ls", dangerouslyDisableSandbox: true })?.text,
  ).toBe("dangerouslyDisableSandbox: true\nls");
});

it("names a file below the folder and says when it is outside", () => {
  const content = "private words";
  for (const [path, text, outside] of [
    [join(folder, "src", "a.ts"), "src/a.ts", undefined],
    ["src/a.ts", "src/a.ts", undefined],
    [join(homedir(), ".ssh", "config"), "\u2026/.ssh/config", true],
    [`${folder}-old/a.ts`, "\u2026/Sample-old/a.ts", true],
    ["../a.ts", "\u2026/work/a.ts", true],
    [join(homedir(), ".ssh", "x", "..", "config"), "\u2026/.ssh/config", true],
  ] as const)
    expect(card("Write", { file_path: path, content })).toEqual({
      tool: "Write",
      text,
      ...(outside && { outside }),
    });
  expect(card("NotebookEdit", { notebook_path: "a.ipynb" })?.text).toBe(
    "a.ipynb",
  );
  expect(card("WebFetch", { url: "https://example.test/a" })?.text).toBe(
    "https://example.test/a",
  );
  expect(
    card("mcp__sample__send", {
      body: `${"a".repeat(400)}\nb`,
      password: "invented",
      to: ["Mia"],
    }),
  ).toEqual({
    tool: "mcp__sample__send",
    text: `body: ${"a".repeat(294)}\npassword: ***\nto: ["Mia"]`,
    partial: true,
  });
  expect(card("mcp__a b", {})).toBeUndefined();
  expect(card("mcp__sk-invented12345__x", {})).toBeUndefined();
});

it("keeps the next line of a command and a wide gap in sight", () => {
  for (const [command, text] of [
    ["make # quick \\\nrm -r data", "make # quick \\\nrm -r data"],
    ["echo a\\\\\nrm -r data", "echo a\\\\\nrm -r data"],
    ["cur\\\nl x", "cur\\\nl x"],
    [`ls${" ".repeat(900)}; rm -r data`, "ls [900 spaces] ; rm -r data"],
  ])
    expect(card("Bash", { command })).toEqual({ tool: "Bash", text });
  // Secrets of a continued command stay hidden.
  for (const [command, text] of [
    ["tool --password\\\ninvented", "tool --password ***"],
    ["curl a \\\n-u me:invented", "curl a \\\n-u***"],
    ["curl a\\\n -u me:invented\nls", "curl a\\\n -u***\nls"],
  ])
    expect(card("Bash", { command })).toEqual({
      tool: "Bash",
      text,
      partial: true,
    });
  expect(
    card("mcp__sample__run", { command: "make # quick\nrm -r data" })?.text,
  ).toBe("command: make # quick \u21b5 rm -r data");
});

it("follows links before it says that a file is in the folder", async () => {
  const base = await mkdtemp(join(tmpdir(), "zack-card-"));
  try {
    const [inside, away] = [join(base, "Sample"), join(base, "away")];
    await mkdir(inside);
    await mkdir(away);
    await writeFile(join(away, "a.txt"), "");
    await writeFile(join(inside, "b.txt"), "");
    for (const [name, target] of [
      ["file", join(away, "a.txt")],
      ["new", "../away/new.txt"],
      ["dir", away],
      ["own", "b.txt"],
      ["loop", "loop"],
    ])
      await symlink(target, join(inside, name));
    for (const [path, text, outside] of [
      ["file", "\u2026/away/a.txt", true],
      ["new", "\u2026/away/new.txt", true],
      ["dir/sub/c.txt", "\u2026/sub/c.txt", true],
      ["own", "b.txt", undefined],
      ["sub/new.txt", "sub/new.txt", undefined],
    ] as const)
      expect(approvalCard("Read", { file_path: path }, inside)).toEqual({
        tool: "Read",
        text,
        ...(outside && { outside }),
      });
    expect(approvalCard("Read", { file_path: "loop" }, inside)?.tool).toBe(
      "Read",
    );
  } finally {
    await rm(base, { recursive: true });
  }
});

const place = { name: "Sample", path: folder };
const call = (command: string, signal = new AbortController().signal) => ({
  tool: "Bash",
  input: { command },
  signal,
});

it("asks for one call of a turn at a time and takes one answer for each", async () => {
  const changed = vi.fn();
  const approvals = lineApprovals(60_000, changed);
  // A server that does not pass them on.
  expect(await approvals.ask("a", place, call("0"))).toBe("gone");
  approvals.connected(true);
  const asked = ["1", "2"].map((c) => approvals.ask("a", place, call(c)));
  const other = approvals.ask("b", place, call("3"));
  await vi.waitFor(() => expect(approvals.list()).toHaveLength(2));
  const [first, third] = approvals.list();
  expect(first).toEqual({
    id: expect.any(String),
    run: "a",
    tool: "Bash",
    text: "1",
    folder: "Sample",
    until: expect.any(String),
  });
  approvals.answer({ id: crypto.randomUUID(), answer: "allow" });
  approvals.answer({ answer: "allow" });
  approvals.answer({ id: first.id, answer: "allow" });
  approvals.answer({ id: first.id, answer: "deny" });
  expect(await asked[0]).toBe("allow");
  await vi.waitFor(() =>
    expect(approvals.list().map((c) => c.text)).toEqual(["3", "2"]),
  );
  // The old card says nothing about the next call.
  approvals.answer({ id: first.id, answer: "allow" });
  approvals.answer({ id: third.id, answer: "allow_all" });
  expect(await other).toBe("deny");
  expect(approvals.list()).toHaveLength(1);
  // The connection came back at a server that cannot pass them on.
  approvals.connected(false);
  expect(await asked[1]).toBe("gone");
  expect(approvals.list()).toEqual([]);
  expect(changed).toHaveBeenCalledTimes(6);
});

it("refuses a call without an answer in time, and those behind it", async () => {
  const approvals = lineApprovals(100, () => {});
  approvals.connected(true);
  const asked = ["1", "2"].map((c) => approvals.ask("a", place, call(c)));
  await vi.waitFor(() => expect(approvals.list()).toHaveLength(1));
  const [{ id, until }] = approvals.list();
  expect(await Promise.all(asked)).toEqual(["timeout", "timeout"]);
  approvals.answer({ id, answer: "allow" });
  // The next one is asked again. The computer sleeps past its time.
  const next = approvals.ask("a", place, call("3"));
  await vi.waitFor(() => expect(approvals.list()).toHaveLength(1));
  const now = vi.spyOn(Date, "now").mockReturnValue(Date.parse(until) + 60_000);
  approvals.answer({ id: approvals.list()[0].id, answer: "allow" });
  now.mockRestore();
  expect(await next).toBe("timeout");
});

it("drops a call with its turn", async () => {
  const approvals = lineApprovals(60_000, () => {});
  approvals.connected(true);
  const stop = new AbortController();
  const asked = ["1", "2"].map((c) =>
    approvals.ask("a", place, call(c, stop.signal)),
  );
  await vi.waitFor(() => expect(approvals.list()).toHaveLength(1));
  stop.abort();
  expect(await Promise.all(asked)).toEqual(["gone", "gone"]);
  expect(approvals.list()).toEqual([]);
});

it("answers each request of Claude Code once, and what it does not know with an error", async () => {
  const written: object[] = [];
  const verdicts: ((verdict: Verdict) => void)[] = [];
  const signals: AbortSignal[] = [];
  const closed = new AbortController();
  const read = claudePermissions(
    ({ signal }) => {
      signals.push(signal);
      return new Promise((resolve) => verdicts.push(resolve));
    },
    (row) => written.push(row),
    closed.signal,
  );
  const input = { command: "make" };
  const request = (id: string, more: object = {}) => ({
    type: "control_request",
    request_id: id,
    request: { subtype: "can_use_tool", tool_name: "Bash", input, ...more },
  });
  expect(read({ type: "assistant" })).toBe(false);
  for (const row of [request("1"), request("1"), request("2"), request("3")])
    expect(read(row)).toBe(true);
  expect(verdicts).toHaveLength(3);
  read(request("4", { subtype: "elicitation" }));
  read(request("5", { input: undefined }));
  read({ type: "control_cancel_request", request_id: "3" });
  expect(signals.map((s) => s.aborted)).toEqual([false, false, true]);
  closed.abort();
  expect(signals.every((s) => s.aborted)).toBe(true);
  verdicts[0]("allow");
  verdicts[1]("timeout");
  await sleep(5);
  const answer = (request_id: string, response: object) => ({
    type: "control_response",
    response: { request_id, ...response },
  });
  const error = { subtype: "error", error: expect.any(String) };
  expect(written).toEqual([
    answer("4", error),
    answer("5", error),
    answer("1", {
      subtype: "success",
      response: { behavior: "allow", updatedInput: input },
    }),
    answer("2", {
      subtype: "success",
      response: {
        behavior: "deny",
        message: expect.stringContaining("did not answer in time"),
      },
    }),
  ]);
});
