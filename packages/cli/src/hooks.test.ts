import {
  appendFile,
  lstat,
  mkdir,
  mkdtemp,
  readFile,
  rm,
  symlink,
  writeFile,
} from "node:fs/promises";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { expect, it, vi } from "vitest";
import {
  changeHooks,
  reportHook,
  reportUnanswered,
  type TerminalPrompt,
} from "./hooks.ts";

it.skipIf(process.platform === "win32")(
  "installs and removes managed hooks through a config symlink",
  async () => {
    const dir = await mkdtemp(join(tmpdir(), "zack-hooks-test-"));
    vi.stubEnv("CLAUDE_CONFIG_DIR", join(dir, "claude"));
    vi.stubEnv("CODEX_HOME", join(dir, "codex"));
    vi.stubEnv("GEMINI_CLI_HOME", join(dir, "gemini"));
    const file = join(dir, "shared.json");
    const link = join(dir, "claude", "settings.json");
    const original = {
      hooks: {
        Notification: [{ hooks: [{ type: "command", command: "unrelated" }] }],
      },
    };
    try {
      await mkdir(join(dir, "claude"));
      await writeFile(file, JSON.stringify(original));
      await symlink("../shared.json", link);
      await changeHooks("install");
      expect((await lstat(link)).isSymbolicLink()).toBe(true);
      expect(await readFile(file, "utf8")).toContain(
        "__zack-request-hook claude",
      );
      expect(await changeHooks("install")).toEqual([]);
      await changeHooks("remove");
      expect((await lstat(link)).isSymbolicLink()).toBe(true);
      expect(JSON.parse(await readFile(file, "utf8"))).toEqual(original);
    } finally {
      vi.unstubAllEnvs();
      await rm(dir, { recursive: true, force: true });
    }
  },
);

/** What a harness sends when it asks for permission, and what it writes. */
const secret = "curl -H 'Authorization: geheim' https://bank.example.test";
async function waitingSession() {
  const dir = await mkdtemp(join(tmpdir(), "zack-prompt-test-"));
  const transcript = join(dir, "session.jsonl");
  await writeFile(transcript, '{"type":"assistant","timestamp":"t0"}\n');
  const sent: { path?: string; body: Record<string, unknown> }[] = [];
  const server = createServer((request, response) => {
    let raw = "";
    request.on("data", (chunk) => (raw += chunk));
    request.on("end", () => {
      const body = JSON.parse(raw);
      sent.push({ path: request.url, body });
      // A server from before `since`.
      const old = sent.length === 1 && server.listenerCount("old") > 0;
      response.writeHead(old ? 400 : 200, {
        "content-type": "application/json",
      });
      response.end(
        JSON.stringify(
          old
            ? { ok: false, error: { code: "validation", message: "since" } }
            : { ok: true, data: { id: "r1", state: "pending" } },
        ),
      );
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  vi.stubEnv(
    "ZACK_URL",
    `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
  );
  vi.stubEnv("ZACK_TOKEN", `zk_${"a".repeat(40)}`);
  const input = {
    hook_event_name: "PermissionRequest",
    session_id: "s-1",
    cwd: join(dir, "exporter"),
    transcript_path: transcript,
    tool_name: "Bash",
    tool_input: { command: secret },
  };
  const prompts: TerminalPrompt[] = [];
  expect(
    await reportHook("claude", JSON.stringify(input), (_harness, prompt) =>
      prompts.push(prompt),
    ),
  ).toBeUndefined();
  return {
    transcript,
    server,
    sent,
    prompt: prompts[0],
    async close() {
      vi.unstubAllEnvs();
      server.closeAllConnections();
      server.close();
      await rm(dir, { recursive: true, force: true });
    },
  };
}
const fast = { settle: 20, wait: 300, poll: 20 };

it("makes no card for a terminal prompt the person answers soon", async () => {
  const session = await waitingSession();
  try {
    // The hook returned without asking the server anything.
    expect(session.sent).toEqual([]);
    const watching = reportUnanswered(session.prompt, fast);
    await delay(120);
    await appendFile(
      session.transcript,
      '{"type":"user","timestamp":"t1","message":{"role":"user"}}\n',
    );
    await watching;
    expect(session.sent).toEqual([]);
  } finally {
    await session.close();
  }
});

it("reports a prompt nobody answers, with where and since when, never the command", async () => {
  const session = await waitingSession();
  try {
    session.server.on("old", () => undefined);
    const watching = reportUnanswered(session.prompt, fast);
    await delay(120);
    // The harness's own bookkeeping is no answer.
    await appendFile(session.transcript, '{"type":"custom-title"}\n');
    await watching;
    const [first, second] = session.sent;
    expect(first).toMatchObject({
      path: "/api/v1/op/request.prompt",
      body: {
        harness: "claude",
        session: "s-1",
        cwd: expect.stringMatching(/exporter$/),
        machine: expect.any(String),
        label: expect.stringContaining("(Bash)"),
        since: expect.stringMatching(/^\d{4}-/),
      },
    });
    // A server that does not know \`since\` still gets the card.
    expect(second.body).not.toHaveProperty("since");
    expect(session.sent).toHaveLength(2);
    expect(JSON.stringify([session.sent, session.prompt])).not.toMatch(
      /curl|geheim|bank/,
    );
  } finally {
    await session.close();
  }
});
