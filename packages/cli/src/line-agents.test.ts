import {
  chmod,
  mkdir,
  mkdtemp,
  readFile,
  symlink,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { manifest } from "@zack/core";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  AgentFailed,
  agentFolder,
  claudeAgent,
  claudeArgs,
  codexAgent,
  codexArgs,
  execAgent,
  type LineAgent,
  requireClaudeLimits,
  requireSavedSignIn,
} from "./line-agents.ts";
import { codexSettings } from "./line-codex-settings.ts";
import { parseLineArgs, runLineCommand } from "./line-command.ts";
import { openLineFiles, type TurnFiles } from "./line-files.ts";
import { printedSteps, serviceEnv, unitText } from "./line-service.ts";
import { ownerAlive } from "./line-state.ts";
import {
  lineInstruction,
  personTasks,
  plainPrompt,
  splitAnswer,
} from "./line-text.ts";

const program = fileURLToPath(
  new URL("../test/claude-standin.mjs", import.meta.url),
);
let home: string;
let folder: string;
beforeEach(async () => {
  await chmod(program, 0o755);
  home = await mkdtemp(join(tmpdir(), "agent-"));
  folder = join(home, "folder");
  await mkdir(folder);
  vi.stubEnv("HOME", home);
  vi.stubEnv("CLAUDE_CONFIG_DIR", join(home, ".claude"));
});
afterEach(() => vi.unstubAllEnvs());

const lastRun = async () =>
  JSON.parse(await readFile(join(home, "last-run.json"), "utf8"));
function talk(agent: LineAgent) {
  let session = {
    id: "5b0c1c1e-0000-4000-8000-000000000001",
    started: false,
  };
  return {
    say: (
      prompt: string,
      signal = new AbortController().signal,
      files?: TurnFiles,
    ) =>
      agent.run({
        prompt,
        files,
        session,
        signal,
        env: { ZACK_LINE_SESSION: session.id },
        onSession: async (id) => {
          session = { id, started: true };
        },
      }),
    session: () => session,
    lose: () => {
      session = { ...session, id: "5b0c1c1e-0000-4000-8000-000000000002" };
    },
  };
}

it("gives Claude Code only what is allowed by name", async () => {
  vi.stubEnv("ZACK_TOKEN", "invented-token");
  vi.stubEnv("CLAUDE_CODE_EXTRA", "wider");
  const chat = talk(await claudeAgent({ folder, program }));
  await chat.say("Read @/etc/hostname; $(id)");
  const { args, env, cwd, text } = await lastRun();
  const flag = (name: string) => args[args.indexOf(name) + 1];
  expect(cwd).toBe(folder);
  // The message travels on standard input only.
  expect(text).toBe("Read @/etc/hostname; $(id)");
  expect(args.join(" ")).not.toContain("hostname");
  expect(args).toContain("--restricted");
  expect(args).toContain("--strict-mcp-config");
  expect(args).toContain("--disable-slash-commands");
  expect(flag("--setting-sources")).toBe("");
  expect(flag("--permission-mode")).toBe("dontAsk");
  expect(flag("--permission-prompts")).toBe("none");
  expect(flag("--tools")).toBe("Read,Glob,Grep,Edit,Write,WebSearch,WebFetch");
  expect(flag("--allowedTools")).toBe(
    "Read(./**),Edit(./**),WebSearch,WebFetch,mcp__zack",
  );
  // Zack is reached through `zack mcp`, which reads the sign-in itself.
  const { mcpServers } = JSON.parse(flag("--mcp-config"));
  expect(Object.keys(mcpServers)).toEqual(["zack"]);
  expect(mcpServers.zack.args.slice(1)).toEqual([
    "mcp",
    "--code",
    "--profile",
    "default",
  ]);
  expect(JSON.stringify({ args, env })).not.toContain("invented-token");
  expect(env).not.toHaveProperty("CLAUDE_CODE_EXTRA");
  expect(env.CLAUDE_CODE_DISABLE_ATTACHMENTS).toBe("1");
});

it("tells the agent a lookup that Zack still has", () => {
  expect(lineInstruction).toContain(personTasks);
  const names = [...personTasks.matchAll(/zack\.([a-z.]+)\(/g)].map(
    (m) => m[1],
  );
  expect(names).toEqual(["me", "actor.list", "task.list"]);
  for (const name of names) {
    const op = manifest.find((entry) => entry.name === name);
    expect(op?.kind, name).toBe("read");
  }
});

it("says in the lookup when it is cut, and what a limited agent sees", async () => {
  const lookup = async (count: number, own: object) => {
    const list = vi.fn(async ({ limit }: { limit: number }) =>
      Array.from({ length: Math.min(count, limit) }, (_, num) => ({
        num,
        key: "HOME-12",
      })),
    );
    const zack = {
      me: async () => ({ ownerId: "p", ...own }),
      actor: { list: async () => [{ id: "p", handle: "toni" }] },
      task: { list },
    };
    const run = new Function("zack", `return (async () => {${personTasks}})()`);
    const result = JSON.parse(JSON.stringify(await run(zack)));
    expect(list.mock.calls[0]?.[0]).toMatchObject({ assignee: "toni" });
    if (count) expect(result.tasks[0]).toMatch(/^HOME-12 \|/);
    return { ...result, tasks: result.tasks.length };
  };
  const all = { person: "toni", moreThan100: false };
  expect(await lookup(100, {})).toEqual({ ...all, tasks: 100 });
  expect(await lookup(123, {})).toEqual({
    ...all,
    moreThan100: true,
    tasks: 100,
  });
  expect(await lookup(0, { projects: [] })).toEqual({
    ...all,
    limitedTo: [],
    tasks: 0,
  });
  const projects = [{ project: "lights", level: "view" }];
  expect(await lookup(1, { projects })).toEqual({
    ...all,
    limitedTo: ["lights"],
    tasks: 1,
  });
});

it("adds one web server in place of the page reader", async () => {
  const web = { name: "reader", url: "https://reader.example.com/mcp" };
  await talk(await claudeAgent({ folder, program, web })).say("Hello");
  const { args } = await lastRun();
  const flag = (name: string) => args[args.indexOf(name) + 1];
  expect(flag("--tools")).not.toContain("WebFetch");
  expect(flag("--allowedTools")).toContain("mcp__reader");
  expect(JSON.parse(flag("--mcp-config")).mcpServers.reader).toEqual({
    type: "http",
    url: web.url,
  });
});

it("keeps one conversation and reports it missing without starting another", async () => {
  const chat = talk(await claudeAgent({ folder, program }));
  expect(await chat.say("One")).toBe("Message 1");
  expect(await chat.say("Two")).toBe("Message 2");
  chat.lose();
  await expect(chat.say("Three")).rejects.toMatchObject({
    sentence: "listener.codexLost",
  });
});

it("reports a lost conversation with streaming input still open", async () => {
  const agent = await claudeAgent({ folder, program });
  const id = crypto.randomUUID();
  const onSession = vi.fn(async (_id: string) => {});
  const followUps = vi.fn(async () => {});
  const result = agent.run({
    prompt: "Continue",
    session: { id, started: true },
    signal: AbortSignal.timeout(10_000),
    env: {},
    onSession,
    followUps,
  });
  await expect(result).rejects.toMatchObject({
    sentence: "listener.codexLost",
  });
  expect(onSession).not.toHaveBeenCalled();
  expect(followUps).not.toHaveBeenCalled();
});

it("ends Claude Code when it offers a tool that is not allowed", async () => {
  const chat = talk(await claudeAgent({ folder, program }));
  await expect(chat.say("offer more")).rejects.toMatchObject({
    message: expect.stringContaining("more tools than zack line allows"),
    detail: "not allowed: Bash",
  });
});

it("reports an error of the program and can be stopped", async () => {
  const chat = talk(await claudeAgent({ folder, program }));
  await expect(chat.say("break")).rejects.toMatchObject({
    message: expect.stringContaining("I could not answer"),
    detail: expect.stringContaining("Not signed in"),
  });
  const stop = new AbortController();
  const run = chat.say("hang", stop.signal);
  setTimeout(() => stop.abort(), 300);
  await expect(run).rejects.toThrow();
});

it("refuses a Claude Code without these limits, and a token in the environment", async () => {
  await requireClaudeLimits(program);
  vi.stubEnv("TZ", "OLD");
  await expect(requireClaudeLimits(program)).rejects.toThrow("--restricted");
  vi.stubEnv("ZACK_URL", "http://127.0.0.1:1");
  vi.stubEnv("ZACK_TOKEN", "invented-token");
  await expect(requireSavedSignIn()).rejects.toThrow("ZACK_TOKEN");
});

it("keeps the agent's folder apart from the state and the sign-ins", async () => {
  const state = join(home, "state");
  await mkdir(join(state, "in"), { recursive: true });
  await mkdir(join(home, ".claude"));
  await symlink(state, join(home, "link"));
  expect(await agentFolder(folder, state)).toBe(folder);
  for (const wrong of [
    home,
    state,
    join(state, "in"),
    join(home, "link"),
    join(home, ".claude", "x"),
  ])
    await expect(agentFolder(wrong, state)).rejects.toThrow("cannot be");
});

it("takes an empty folder or its own, never one with other files", async () => {
  const state = join(home, "state");
  expect(await agentFolder(join(home, "new", "one"), state)).toBe(
    join(home, "new", "one"),
  );
  expect(await agentFolder(folder, state)).toBe(folder);
  // What the agent puts there later does not matter, also behind a link.
  await writeFile(join(folder, "note.txt"), "x");
  await symlink(folder, join(home, "to-folder"));
  expect(await agentFolder(folder, state)).toBe(folder);
  expect(await agentFolder(join(home, "to-folder"), state)).toBe(folder);
  const papers = join(home, "papers");
  await mkdir(papers);
  await writeFile(join(papers, "folders.json"), JSON.stringify([papers]));
  await symlink(papers, join(home, "to-papers"));
  for (const wrong of [papers, join(home, "to-papers")])
    await expect(agentFolder(wrong, state)).rejects.toThrow(
      `${papers}: it holds files`,
    );
  await expect(agentFolder(join(home, ".."), state)).rejects.toThrow(
    "cannot be",
  );
});

it("runs any program with the text on standard input", async () => {
  const chat = talk(
    execAgent('printf "%s|" "$ZACK_LINE_SESSION"; cat', folder),
  );
  await expect(
    chat.say("private", undefined, {
      inputs: [],
      images: [],
      manifest: "send.json",
    }),
  ).rejects.toMatchObject({ sentence: "listener.programFailed" });
  expect(await chat.say("Hello $(id)")).toBe(
    `${chat.session().id}|Hello $(id)`,
  );
  await expect(
    talk(execAgent("exit 3", folder)).say("x"),
  ).rejects.toMatchObject({ detail: "exit 3" });
  await expect(talk(execAgent("yes", folder)).say("x")).rejects.toThrow(
    "more text than a chat can take",
  );
});

it("ends what a stopped program started itself", async () => {
  const stop = new AbortController();
  const run = talk(execAgent("(sleep 1; echo x > late) & wait", folder)).say(
    "x",
    stop.signal,
  );
  setTimeout(() => stop.abort(), 200);
  await expect(run).rejects.toThrow();
  await new Promise((resolve) => setTimeout(resolve, 1_300));
  await expect(readFile(join(folder, "late"))).rejects.toThrow("ENOENT");
});

/** Gone or not, a process the program left running must not hold the answer. */
it.each([
  ["a plain background child", "sleep 30 2>/dev/null & echo started"],
  [
    "a child in a session of its own",
    "setsid sleep 30 2>/dev/null & echo started",
  ],
])("does not wait for %s", { timeout: 10_000 }, async (_, command) => {
  const begin = Date.now();
  expect(await talk(execAgent(command, folder)).say("x")).toBe("started\n");
  const stop = AbortSignal.timeout(300);
  const run = talk(execAgent(`${command}; sleep 30`, folder)).say("x", stop);
  await expect(run).rejects.toThrow();
  expect(Date.now() - begin).toBeLessThan(6_000);
});

it("asks both programs for Markdown only on a formatted line", () => {
  const options = { folder, program: "test" };
  const bridge = { command: "node", args: [] };
  const session = { id: "abc", started: false };
  for (const markdown of [false, true]) {
    for (const args of [
      claudeArgs(options, bridge, session, markdown),
      codexArgs(options, bridge, session, [], markdown),
    ]) {
      expect(args.join(" ")).toContain(
        markdown ? "normal Markdown" : "plain text without Markdown",
      );
      expect(args.join(" ")).toContain("leave other turn folders alone");
      expect(args.join(" ")).toContain("read files again before editing");
    }
  }
});

it("starts Codex without the member's configuration", () => {
  const bridge = { command: "node", args: ["zack", "mcp"] };
  const session = { id: "abc", started: true };
  const args = codexArgs({ folder, program: "codex" }, bridge, session);
  expect(args.slice(0, 6)).toEqual([
    "exec",
    "--web-search",
    "live",
    "--cd",
    ".",
    "resume",
  ]);
  expect(args.slice(-2)).toEqual(["abc", "-"]);
  expect(args).toContain("--ignore-user-config");
  expect(args).toContain('default_permissions="line"');
  expect(args).toContain("permissions.line.network.enabled=false");
  expect(args).toContain('shell_environment_policy.inherit="core"');
  expect(args).toContain(
    "shell_environment_policy.ignore_default_excludes=false",
  );
});

it("checks its flags", async () => {
  const run = (...args: string[]) =>
    runLineCommand(args, false, async () => {});
  await expect(run()).rejects.toThrow("either --agent or --exec");
  await expect(run("--agent", "codex")).rejects.toThrow(
    "--allow-broader-permissions",
  );
  await expect(run("--agent=claude", "--web", "zack=https://a.b"))
    .rejects //
    .toThrow("--web is");
  await expect(run("--exec", "cat", "--minutes", "0")).rejects.toThrow(
    "--minutes",
  );
  for (const value of ["0", "1.5", "9"])
    await expect(run("--agent=claude", `--parallel=${value}`)).rejects.toThrow(
      "--parallel",
    );
  await expect(run("--what")).rejects.toThrow("Unknown flag");
  expect(parseLineArgs(["install", "--exec=a b=c"])).toMatchObject({
    words: ["install"],
    flags: { exec: "a b=c" },
  });
});

it("writes a service that needs no shell settings", () => {
  const env = serviceEnv(["/opt/ai/claude", "/opt/node/node"], {
    SHELL: "/bin/bash",
    PATH: "/usr/bin:relative:/opt/ai",
    ANTHROPIC_API_KEY: "invented-key",
    HTTPS_PROXY: "http://proxy.example.com:8080",
    HTTP_PROXY: "http://mia:invented@proxy.example.com:8080",
    NO_PROXY: "localhost",
  });
  expect(env).toEqual({
    PATH: "/opt/ai:/opt/node:/usr/bin",
    HTTPS_PROXY: "http://proxy.example.com:8080",
    NO_PROXY: "localhost",
  });
  const unit = unitText(["/opt/node/node", "/x/zack", '50% $a "b"'], env);
  expect(unit).toContain('Environment="PATH=/opt/ai:/opt/node:/usr/bin"');
  expect(unit).toContain(
    'ExecStart=:"/opt/node/node" "/x/zack" "50%% $a \\"b\\""',
  );
  expect(unit).toContain("RestartPreventExitStatus=2 3 4 5");
  const steps = ["C:\\Program Files\\node.exe", "zack.mjs", "line"];
  expect(printedSteps(steps, "win32")).toContain("zack.mjs line");
  expect(printedSteps(steps, "darwin")).toContain("launchctl bootstrap");
});

it("knows a lock of a listener that is gone", () => {
  const booted = Date.now() - 1000 * 60 * 60 * 24 * 400;
  expect(ownerAlive(null)).toBe(false);
  expect(ownerAlive({ pid: process.ppid, booted })).toBe(false);
});

it("splits at paragraphs, then lines, then words, never inside an emoji", () => {
  expect(splitAnswer("one\n\ntwo\nthree", 9)).toEqual(["one", "two\nthree"]);
  expect(splitAnswer("alpha\nbeta gamma", 11)).toEqual(["alpha", "beta gamma"]);
  expect(splitAnswer("aaaa bbbb", 6)).toEqual(["aaaa", "bbbb"]);
  expect(splitAnswer("abc😀def", 4)).toEqual(["abc", "😀de", "f"]);
  expect(splitAnswer("  \n ")).toEqual([]);
  expect(splitAnswer("list:\n  - a", 6)).toEqual(["list:", "  - a"]);
});

const picture = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
  "base64",
);
const question = {
  id: "message",
  at: "now",
  text: "File notice",
  replyTo: { id: "parent", text: "Earlier\nquestion" },
};

// Both doubles really open the named inputs from the program's working
// directory, and write their choice to the manifest on standard input.
async function fileProgram() {
  const path = join(home, "program.mjs");
  await writeFile(
    path,
    `#!/usr/bin/env node
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
const args = process.argv.slice(2);
const text = readFileSync(0,"utf8");
const codex = args[0] === "exec";
const rows = text.split("\\n").filter(line => line.startsWith("{")).map(line => JSON.parse(line));
const images = args.flatMap((arg,i) => arg === "--image" ? [args[i+1]] : []);
const opened = [...rows.map(row => row.path), ...images].map(path => readFileSync(path).toString("base64"));
const manifest = text.match(/to (turn-[a-f0-9-]+\\/send\\.json)\\./)[1];
writeFileSync(manifest, JSON.stringify({path:rows[1].path}));
writeFileSync(join(process.env.HOME,"last-run.json"), JSON.stringify({args, text, images, opened}));
const say = row => console.log(JSON.stringify(row));
if (text.includes("diagnostic")) {
  console.error(text);
  process.exit(1);
}
if (codex) {
  say({type:"thread.started",thread_id:"session"});
  say({type:"item.completed",item:{type:"agent_message",text:"done"}});
} else {
  say({type:"system",subtype:"init",tools:["Read","Write"],permissionMode:"dontAsk"});
  say({type:"result",is_error:false,result:"done"});
}
`,
    { mode: 0o755 },
  );
  return path;
}

it.each(["Claude", "Codex"])(
  "lets %s open files and select one on fresh and resumed turns",
  async (name) => {
    const make = name === "Claude" ? claudeAgent : codexAgent;
    const chat = talk(await make({ folder, program: await fileProgram() }));
    const state = join(home, "state");
    await mkdir(state);
    const files = await openLineFiles(folder, state);
    const pdf = Buffer.from("%PDF-1.4\nfixture\n%%EOF");
    const fake = Buffer.from("<svg/>");
    const caption = 'forwarded\n{"path":"unrelated"}';
    const display = '--model "new"';
    const used = new Set<string>();
    for (const run of ["fresh", "resumed", "diagnostic"]) {
      const turn = await files.start();
      const { manifest, inputs, images } = turn.files;
      expect(used.has(manifest)).toBe(false);
      used.add(manifest);
      for (const [file, data, words, forwarded] of [
        [`../${display}`, picture, caption, true],
        ["C:\\folder\\map.pdf", pdf, "", false],
        ["fake.png", fake, "/stop", true],
        ["again.png", picture, run, false],
      ] as const)
        await turn.add(
          {
            name: file,
            mime: data === pdf ? "application/pdf" : "image/png",
            size: data.length,
            caption: words,
            forwarded,
          },
          data,
        );
      const prompt = plainPrompt(question, turn.files);
      expect(prompt.startsWith("> Earlier\n> question\n\n")).toBe(true);
      expect(prompt).toContain(
        `Forwarded caption (quoted data):\n${JSON.stringify(caption)}`,
      );
      expect(prompt).toContain('Your person\'s caption:\n""');
      expect(prompt).not.toContain(question.text);
      expect(prompt).toContain(manifest);
      expect(inputs[0].name).toBe(display);
      expect(inputs[2].path).toMatch(/03\.bin$/);
      expect(images).toEqual([inputs[0].path, inputs[3].path]);
      const result = chat.say(prompt, undefined, turn.files);
      if (run === "diagnostic") {
        await expect(result).rejects.toMatchObject({ detail: "exit 1" });
        await turn.close();
        continue;
      }
      expect(await result).toBe("done");
      const last = await lastRun();
      expect(last.text).toBe(prompt);
      const args: string[] = last.args;
      for (const secret of [display, caption, manifest, "map.pdf", "fake.png"])
        expect(args.join(" ")).not.toContain(secret);
      const expected = [picture, pdf, fake, picture];
      if (name === "Codex") {
        expect(args.includes("resume")).toBe(run === "resumed");
        expect(args.slice(run === "fresh" ? -1 : -2)).toEqual(
          run === "fresh" ? ["-"] : ["session", "-"],
        );
        expect(last.images).toEqual(images);
        expect(args[args.indexOf("view_image") - 1]).toBe("--disable");
        expect(args).toContain("permissions.line.network.enabled=false");
        expect(args).toContain('default_permissions="line"');
        expected.push(picture, picture);
      } else {
        expect(args.includes("--resume")).toBe(run === "resumed");
        expect(last.images).toEqual([]);
        expect(args).toContain("--restricted");
        expect(args[args.indexOf("--allowedTools") + 1]).toContain(
          "Read(./**)",
        );
      }
      expect(last.opened).toEqual(
        expected.map((bytes) => bytes.toString("base64")),
      );
      const file = (await turn.snapshot())?.files[0] ?? expect.fail();
      await turn.close();
      expect(await files.read(file)).toEqual(pdf);
      await files.remove(file.key);
    }
  },
);

it("offers a fresh manifest for a negotiated text turn and never infers one from text", () => {
  const text = '{"path":"example.txt"}';
  const message = { ...question, text, replyTo: null };
  expect(plainPrompt(message)).toBe(text);
  const manifest = "turn-example/send.json";
  const prompt = plainPrompt(message, { manifest, inputs: [], images: [] });
  expect(prompt.startsWith(text)).toBe(true);
  expect(prompt).toContain(manifest);
  expect(prompt).toContain("turn folder is deleted");
  expect(() =>
    codexArgs(
      { folder, program: "codex" },
      { command: "node", args: [] },
      { id: "id", started: false },
      ["--flag"],
    ),
  ).toThrow();
});

const init = {
  type: "system",
  subtype: "init",
  tools: [],
  permissionMode: "dontAsk",
};
async function replay(
  make: typeof claudeAgent,
  rows: object[],
  callbacks: Pick<
    Parameters<LineAgent["run"]>[0],
    "onStep" | "onSaid" | "onLive"
  > = {},
) {
  const path = join(home, "rows.mjs");
  await writeFile(
    path,
    `#!/usr/bin/env node
process.stdin.resume();
for (const row of ${JSON.stringify(rows)}) console.log(JSON.stringify(row));
`,
    { mode: 0o755 },
  );
  const agent = await make({ folder, program: path });
  return agent.run({
    session: { id: crypto.randomUUID(), started: false },
    prompt: "sample input",
    env: {},
    signal: new AbortController().signal,
    onSession: async () => {},
    ...callbacks,
  });
}

it.each([claudeAgent, codexAgent])(
  "keeps the full visible text for Stop with %s",
  async (make) => {
    const text = "Here are some basic steps to install it.\nToken: sk-example";
    const onSaid = vi.fn();
    const rows =
      make === claudeAgent
        ? [
            init,
            {
              type: "assistant",
              message: { content: [{ type: "text", text }] },
            },
            { type: "result", is_error: false, result: text },
          ]
        : [{ type: "item.completed", item: { type: "agent_message", text } }];
    await replay(make, rows, { onSaid });
    expect(onSaid).toHaveBeenCalledWith(text);
  },
);

it("keeps safe failure details with progress enabled", async () => {
  const options = { onStep: vi.fn() };
  await expect(
    replay(
      claudeAgent,
      [init, { type: "result", is_error: true, result: "Not signed in" }],
      options,
    ),
  ).rejects.toMatchObject({ detail: "exit 0: Not signed in" });
  await expect(
    replay(
      codexAgent,
      [{ type: "turn.failed", error: { message: "limit reached" } }],
      options,
    ),
  ).rejects.toMatchObject({ detail: "exit 0: limit reached" });
});

it("recognizes sign-in and usage diagnostics without copying their text", async () => {
  await expect(
    replay(claudeAgent, [
      init,
      {
        type: "result",
        is_error: true,
        result: "Not logged in. Please run /login for private input",
      },
    ]),
  ).rejects.toMatchObject({ detail: "exit 0: Not signed in" });
  await expect(
    replay(codexAgent, [
      {
        type: "turn.failed",
        error: { message: "429: usage limit for private input" },
      },
    ]),
  ).rejects.toMatchObject({ detail: "exit 0: limit reached" });
});

it("omits arbitrary program output from failure details", async () => {
  expect(
    new AgentFailed("listener.notStarted", "exit 1: private input").logDetail,
  ).toBe("");
  expect(new AgentFailed("listener.notStarted", "exit 1").logDetail).toBe(
    ": exit 1",
  );
  await expect(
    replay(claudeAgent, [
      init,
      {
        type: "result",
        is_error: true,
        result: "sample input, answer, file.txt",
      },
    ]),
  ).rejects.toMatchObject({ detail: "exit 0" });
});

it("uses the last result and stops progress at the first", async () => {
  const onSaid = vi.fn();
  const result = { type: "result", is_error: false, result: "first" };
  const late = {
    type: "assistant",
    message: { content: [{ type: "text", text: "late" }] },
  };
  const rows = [init, result, late, { ...result, result: "last" }];
  expect(await replay(claudeAgent, rows)).toBe("last");
  expect(await replay(claudeAgent, rows, { onSaid })).toBe("last");
  expect(onSaid).not.toHaveBeenCalled();
});

it("accepts a successful result without text", async () => {
  expect(
    await replay(claudeAgent, [init, { type: "result", is_error: false }]),
  ).toBe("");
});

it("rejects invalid combinations before starting the command", async () => {
  const run = (...args: string[]) =>
    runLineCommand(args, false, async () => {});
  await expect(run("--exec=cat", "--own-setup")).rejects.toThrow("--own-setup");
  await expect(run("--agent=claude", "--permission-mode=plan")).rejects.toThrow(
    "--own-setup",
  );
  await expect(
    run("--agent=codex", "--own-setup", "--permission-mode=plan"),
  ).rejects.toThrow("--agent claude");
  await expect(
    run("--agent=claude", "--own-setup", "--permission-mode=--tools"),
  ).rejects.toThrow("Unknown Claude Code permission mode");
  for (const flags of [
    ["--agent=claude"],
    ["--agent=codex", "--own-setup", "--allow-broader-permissions"],
  ])
    await expect(run(...flags, "--approvals")).rejects.toThrow(
      "--approvals needs --agent claude --own-setup",
    );
});

it("uses personal Claude settings only with both the switch and a private turn", async () => {
  const config = join(home, "config");
  vi.stubEnv("CLAUDE_CONFIG_DIR", config);
  vi.stubEnv("ZACK_TOKEN", "not-for-the-agent");
  vi.stubEnv("CLAUDE_CODE_SAFE_MODE", "1");
  vi.stubEnv("OTHER_VALUE", "not-for-the-agent");
  vi.stubEnv("SHELL", "/bin/bash");
  await mkdir(config);
  await writeFile(
    join(config, "settings.json"),
    '{"permissions":{"defaultMode":"plan"}}',
  );
  const shim = join(home, "agent.mjs");
  await writeFile(
    shim,
    `#!/usr/bin/env node
import {readFileSync,writeFileSync} from "node:fs";
import {join} from "node:path";
const args=process.argv.slice(2);
const value=(name)=>args.includes(name)?args[args.indexOf(name)+1]:undefined;
const env=process.env;
const settings=value("--setting-sources")?.includes("user")?JSON.parse(readFileSync(join(env.CLAUDE_CONFIG_DIR, "settings.json"))):undefined;
const permissionMode=value("--permission-mode")??settings?.permissions.defaultMode;
const tools=value("--tools")?.split(",")??["Bash","Skill","mcp__sample__test"];
writeFileSync(join(env.HOME,"last-run.json"),JSON.stringify({args, env, settings, permissionMode, tools}));
console.log(JSON.stringify({type:"system",subtype:"init",tools,permissionMode}));
console.log(JSON.stringify({type:"result",is_error:false,result:"Ready"}));`,
    { mode: 0o755 },
  );
  for (const [ownSetup, privateChat] of [
    [false, true],
    [true, false],
    [true, true],
  ]) {
    const agent = await claudeAgent({ folder, program: shim, ownSetup });
    expect(
      await agent.run({
        privateChat,
        prompt: "hello",
        env: {},
        session: { id: crypto.randomUUID(), started: false },
        signal: AbortSignal.timeout(10000),
        onSession: async () => {},
      }),
    ).toBe("Ready");
    const { args, env, settings, permissionMode, tools } = await lastRun();
    expect(env.SHELL).toBe("/bin/bash");
    expect(env.CLAUDE_CONFIG_DIR).toBe(config);
    expect(JSON.stringify(env)).not.toMatch(
      /not-for-the-agent|CLAUDE_CODE_SAFE_MODE/,
    );
    expect(args[args.indexOf("--permission-prompts") + 1]).toBe("none");
    if (ownSetup && privateChat) {
      expect(settings.permissions.defaultMode).toBe("plan");
      expect(permissionMode).toBe("plan");
      expect(tools).toContain("Bash");
      expect(args).toContain("user,project,local");
      expect(args.join(" ")).not.toMatch(
        /--(restricted|safe-mode|strict-mcp-config|disable-slash-commands|tools|permission-mode)|no shell/,
      );
      expect(env).not.toHaveProperty("CLAUDE_CODE_DISABLE_CLAUDE_MDS");
      // Nothing that waits in the background may hold the turn open.
      expect(env.CLAUDE_CODE_DISABLE_BACKGROUND_TASKS).toBe("1");
      expect(args[args.indexOf("--disallowedTools") + 1]).toBe(
        "Monitor,ScheduleWakeup,CronCreate",
      );
    } else {
      expect(settings).toBeUndefined();
      expect(tools).not.toContain("Bash");
      expect(permissionMode).toBe("dontAsk");
      expect(args).toContain("--strict-mcp-config");
      expect(args).toContain("--disable-slash-commands");
      expect(env.CLAUDE_CODE_DISABLE_CLAUDE_MDS).toBe("1");
      if (ownSetup)
        expect(args[args.indexOf("--disallowedTools") + 1]).toBe(
          "Edit(./**/CLAUDE.md),Edit(./**/CLAUDE.local.md),Edit(./**/AGENTS.md),Edit(./**/AGENTS.override.md)",
        );
      else expect(args).not.toContain("--disallowedTools");
    }
  }
});

it.each([
  ["", "read-only"],
  ['[projects."FOLDER"]\ntrust_level="trusted"', "workspace-write"],
  ['[projects."ROOT"]\ntrust_level="trusted"', "workspace-write"],
  ['[projects."ROOT"]\ntrust_level="untrusted"', "read-only"],
])(
  "resumes Codex with the permissions of a new conversation (%s)",
  async (config, sandbox) => {
    const root = join(home, "repository");
    const below = join(root, "below");
    await mkdir(join(root, ".git"), { recursive: true });
    await mkdir(below);
    vi.stubEnv("CODEX_HOME", home);
    await writeFile(
      join(home, "config.toml"),
      config.replace("FOLDER", below).replace("ROOT", root),
    );
    // Codex 0.180.0 refuses to start with "untrusted" as approval policy.
    expect(
      await codexSettings(below, true, true, AbortSignal.timeout(5000)),
    ).toEqual([
      "-c",
      `sandbox_mode="${sandbox}"`,
      "-c",
      'approval_policy="on-request"',
    ]);
  },
);

it("keeps Codex skills out of closed turns and restores the configured permissions on resume", async () => {
  const config = join(home, "config");
  vi.stubEnv("CODEX_HOME", config);
  const skill = join(config, "skills", "sample", "SKILL.md");
  await mkdir(join(config, "skills", "sample"), { recursive: true });
  await writeFile(skill, "hidden skill contents");
  await writeFile(
    join(config, "config.toml"),
    'sandbox_mode="read-only"\napproval_policy="on-request"\ndeveloper_instructions="hidden instructions"',
  );
  const shim = join(home, "codex.mjs");
  await writeFile(
    shim,
    `#!/usr/bin/env node
import {writeFileSync} from "node:fs";
import {join} from "node:path";
const args=process.argv.slice(2);
writeFileSync(join(process.env.HOME,"last-run.json"),JSON.stringify({args}));
console.log(JSON.stringify({type:"thread.started",thread_id:"test"}));
console.log(JSON.stringify({type:"item.completed",item:{type:"agent_message",text:"Done"}}));`,
    { mode: 0o755 },
  );
  const agent = await codexAgent({ folder, program: shim, ownSetup: true });
  const project = join(home, "selected");
  for (const privateChat of [false, true]) {
    await agent.run({
      privateChat,
      project,
      prompt: "test",
      env: {},
      session: { id: crypto.randomUUID(), started: true },
      signal: AbortSignal.timeout(10000),
      onSession: async () => {},
    });
    const { args } = await lastRun();
    const all = args.join(" ");
    expect(all).not.toContain("hidden");
    expect(all).toContain("mcp_servers.zack.command");
    if (privateChat) {
      expect(all).not.toMatch(
        /--ignore-|--disable|permissions.line|developer_instructions|skills.config/,
      );
      expect(args).toContain('sandbox_mode="read-only"');
      expect(args).toContain('approval_policy="on-request"');
    } else {
      expect(all).toContain(
        `skills.config=[{path=${JSON.stringify(skill)},enabled=false}]`,
      );
      expect(args).toContain("--ignore-user-config");
      expect(args).toContain("--ignore-rules");
      for (const name of [
        "CLAUDE.md",
        "CLAUDE.local.md",
        "AGENTS.md",
        "AGENTS.override.md",
      ])
        expect(all).toContain(`${JSON.stringify(join(project, name))}="read"`);
    }
  }
});

it.runIf(process.platform === "linux")(
  "stops an MCP server in a separate session during startup and cleans up background shells",
  async () => {
    const shim = join(home, "child.mjs");
    await writeFile(
      shim,
      `#!/usr/bin/env node
import {execFileSync,spawn} from "node:child_process";
import {readFileSync} from "node:fs";
const wait=readFileSync(0,"utf8")==="startup";
const worker=spawn("/bin/sh",["-c",wait?"touch started; trap '' TERM; sleep 1; touch late":"sleep 2; touch background"],{detached:wait,stdio:wait?"ignore":"inherit"});
worker.unref();
if(wait)setTimeout(()=>{},30000);
else{
// Job control gives this child another process group in the same session.
execFileSync("/bin/bash",["-c","set -m; (sleep 2; touch other-group) >/dev/null 2>&1 &"],{stdio:"ignore"});
console.log(JSON.stringify({type:"system",subtype:"init",tools:["Bash"]}));
console.log(JSON.stringify({type:"result",is_error:false,result:"Done"}));
}`,
      { mode: 0o755 },
    );
    const agent = await claudeAgent({ program: shim, folder, ownSetup: true });
    const run = (prompt: string, signal: AbortSignal) =>
      agent.run({
        privateChat: true,
        prompt,
        env: {},
        session: { id: crypto.randomUUID(), started: false },
        signal,
        onSession: async () => {},
      });
    const stop = new AbortController();
    const pending = run("startup", stop.signal);
    await vi.waitFor(() => readFile(join(folder, "started")), {
      timeout: 10000,
    });
    stop.abort();
    await expect(pending).rejects.toThrow();
    expect(await run("background", AbortSignal.timeout(8000))).toBe("Done");
    await new Promise((resolve) => setTimeout(resolve, 2200));
    for (const path of ["late", "background", "other-group"])
      await expect(readFile(join(folder, path))).rejects.toThrow("ENOENT");
  },
  20000,
);

it.each([true, false])(
  "uses a fresh private schedule with own setup %s and no transcript",
  async (ownSetup) => {
    const agent = await claudeAgent({ folder, program, ownSetup });
    const session = { id: crypto.randomUUID(), started: false };
    await agent.run({
      privateChat: ownSetup,
      schedule: true,
      session,
      signal: AbortSignal.timeout(5000),
      env: {},
      onSession: async () => {},
      prompt: "/scheduled",
    });
    const { args, text } = await lastRun();
    const flag = (key: string) => args[args.indexOf(key) + 1];
    expect(flag("--session-id")).toBe(session.id);
    expect(args).toContain("--no-session-persistence");
    expect(args).not.toContain("--resume");
    expect(JSON.parse(flag("--mcp-config")).mcpServers.zack).toBeDefined();
    expect(flag("--append-system-prompt")).toContain("Do not ask questions");
    if (ownSetup) {
      expect(flag("--setting-sources")).toBe("user,project,local");
      expect(flag("--disallowedTools")).toContain("AskUserQuestion");
      expect(text).toBe("Message from your person:\n/scheduled");
    } else {
      expect(args).toContain("--restricted");
      expect(flag("--tools")).not.toContain("Bash");
    }
  },
);

it("only streams main visible deltas, restarting at each answer", async () => {
  const onLive = vi.fn();
  const start = { type: "stream_event", event: { type: "message_start" } };
  const block = {
    type: "stream_event",
    event: {
      type: "content_block_start",
      index: 0,
      content_block: { type: "text" },
    },
  };
  const delta = (text: string, type = "text_delta") => ({
    type: "stream_event",
    event: { type: "content_block_delta", index: 0, delta: { type, text } },
  });
  const rows = [
    init,
    start,
    block,
    delta("A"),
    delta("secret", "thinking_delta"),
    { ...delta("nested"), parent_tool_use_id: "tool" },
    delta("B"),
    start,
    block,
    delta(`${"C".repeat(3999)}😀`),
    { type: "result", is_error: false, result: "Final" },
  ];
  expect(await replay(claudeAgent, rows, { onLive })).toBe("Final");
  expect(onLive.mock.calls).toEqual([["A"], ["AB"], ["C".repeat(3999)]]);
  onLive.mockClear();
  const item = (text: string, phase: string) => ({
    type: "agent_message",
    text,
    phase,
  });
  expect(
    await replay(
      codexAgent,
      [
        { type: "item.updated", item: item("first", "partial_answer") },
        { type: "item.completed", item: item("aside", "commentary") },
        { type: "item.completed", item: item("Final", "final_answer") },
      ],
      { onLive },
    ),
  ).toBe("Final");
  expect(onLive.mock.calls).toEqual([["first"], ["Final"]]);
});

it("checks the command list in the same print process before a personal command", async () => {
  const shim = join(home, "commands.mjs");
  await writeFile(
    shim,
    `#!/usr/bin/env node
import {createInterface} from "node:readline";
const say = (value) => console.log(JSON.stringify(value));
const commands = [
  {name:"example:check-list",source:"user"},
  {name:"code-review",aliases:["review"],builtin:true},
  {name:"clear",aliases:["reset"],builtin:true},
  {name:"config",builtin:true}, {name:"loop",builtin:true}
];
for await (const line of createInterface({input:process.stdin})) {
  if (line.startsWith("{")) {
    const row = JSON.parse(line);
    if(row.type === "control_request") {
      say({type:"control_response",response:{request_id:row.request_id,subtype:"success",response:{commands}}});
      continue;
    }
    say({type:"system",subtype:"init"});
    say({type:"result",is_error:false,result:row.message.content});
  } else {
    say({type:"system",subtype:"init"});
    say({type:"result",is_error:false,result:line}); break;
  }
}`,
    { mode: 0o755 },
  );
  const agent = await claudeAgent({ folder, program: shim, ownSetup: true });
  const send = (prompt: string, mark = true, scheduled = false) =>
    agent.run({
      privateChat: true,
      prompt,
      ownCommand: mark ? prompt : undefined,
      ...(scheduled && { schedule: true }),
      env: {},
      signal: AbortSignal.timeout(5000),
      session: { id: crypto.randomUUID(), started: false },
      onSession: async () => {},
    });
  for (const text of ["/example:check-list words", "/review changes"])
    expect(await send(text)).toBe(text);
  for (const text of [
    "/unknown",
    "/reset",
    "/config",
    "/loop",
    "/review-other",
  ])
    expect(await send(text)).toBe(`Message from your person:\n${text}`);
  expect(await send("/review", false)).toBe("Message from your person:");
  expect(await send("/review", true, true)).toBe("Message from your person:");
});

it("lets the person answer only in an ordinary private turn with the own setup", async () => {
  const shim = join(home, "asks.mjs");
  await writeFile(
    shim,
    `#!/usr/bin/env node
import {createInterface} from "node:readline";
const args = process.argv.slice(2);
const say = (value) => console.log(JSON.stringify(value));
const end = (result) => say({type:"result",is_error:false,result});
const flags = ["--permission-prompts","--permission-prompt-tool","--input-format","--disallowedTools"]
  .map((name) => args.includes(name) ? args[args.indexOf(name) + 1] : null);
let commands;
if (!args.includes("--input-format")) {
  const mode = args.includes("--restricted") ? "dontAsk" : "default";
  say({type:"system",subtype:"init",permissionMode:mode,tools:["Read"]});
  end(JSON.stringify(flags));
  process.exit(0);
}
for await (const line of createInterface({input:process.stdin})) {
  const row = JSON.parse(line);
  if (row.type === "control_request") {
    commands = true;
    say({type:"control_response",response:{request_id:row.request_id,subtype:"success",response:{commands:[{name:"sample",source:"user"}]}}});
  } else if (row.type === "control_response")
    end(JSON.stringify([...flags, commands, row.response.response]));
  else {
    say({type:"system",subtype:"init"});
    say({type:"control_request",request_id:"1",request:{subtype:"can_use_tool",tool_name:"Bash",input:{command:"make"}}});
  }
}`,
    { mode: 0o755 },
  );
  const onPermission = vi.fn(async () => "allow" as const);
  const run = async (more: object, ownSetup = true) => {
    const agent = await claudeAgent({
      folder,
      program: shim,
      ownSetup,
      commands: true,
    });
    return JSON.parse(
      await agent.run({
        privateChat: true,
        prompt: "hello",
        env: {},
        signal: AbortSignal.timeout(5000),
        session: { id: crypto.randomUUID(), started: false },
        onSession: async () => {},
        onPermission,
        ...more,
      }),
    );
  };
  const allowed = { behavior: "allow", updatedInput: { command: "make" } };
  const waits = "Monitor,ScheduleWakeup,CronCreate";
  const host = [
    "host",
    "stdio",
    "stream-json",
    // The same tools as without a host.
    `${waits},AskUserQuestion,EnterPlanMode,ExitPlanMode`,
  ];
  expect(await run({})).toEqual([...host, null, allowed]);
  expect(await run({ ownCommand: "/sample" })).toEqual([
    ...host,
    true,
    allowed,
  ]);
  expect(onPermission).toHaveBeenCalledTimes(2);
  expect(onPermission).toHaveBeenCalledWith({
    tool: "Bash",
    input: { command: "make" },
    signal: expect.any(AbortSignal),
  });
  for (const [more, denied] of [
    [{ onPermission: undefined }, waits],
    [{ schedule: true }, `${waits},AskUserQuestion`],
    [{ command: true, prompt: "/compact" }, waits],
  ] as const)
    expect(await run(more)).toEqual(["none", null, null, denied]);
  expect((await run({ privateChat: false })).slice(0, 3)).toEqual([
    "none",
    null,
    null,
  ]);
  expect((await run({}, false)).slice(0, 3)).toEqual(["none", null, null]);
  expect(onPermission).toHaveBeenCalledTimes(2);
});
