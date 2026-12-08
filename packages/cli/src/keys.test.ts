import { spawn } from "node:child_process";
import { once } from "node:events";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";

const keyModule = fileURLToPath(new URL("./keys.ts", import.meta.url));

function fixture(program: string) {
  const wrapper = [
    "import { runKey } from " + JSON.stringify(keyModule),
    "const value = process.env.FIXTURE_VALUE; delete process.env.FIXTURE_VALUE;",
    "const result = await runKey(async () => ({values: {APP_KEY: value}}), ['APP_KEY'], [process.argv[1], '-e', process.argv[2]]);",
    "if (typeof result === 'string') process.kill(process.pid, result); else process.exitCode = result;",
  ].join("\n");
  return spawn("bun", ["-e", wrapper, process.execPath, program], {
    env: {
      PATH: process.env.PATH,
      FIXTURE_VALUE: "üfixture.+",
      ZACK_TOKEN: "fixture-agent",
    },
    stdio: ["pipe", "pipe", "pipe"],
  });
}

it("streams a prompt, stdin and more than 8 MiB while masking split UTF-8 on both pipes", async () => {
  const child = fixture(
    [
      "const key = Buffer.from(process.env.APP_KEY);",
      "process.stdout.write('ready\\n');",
      "process.stdin.once('data', input => {",
      "  if (input.toString() !== 'go' || process.env.ZACK_TOKEN !== 'fixture-agent') process.exit(1);",
      "  for (const pipe of [process.stdout,process.stderr]) pipe.write(key.subarray(0,1));",
      "  setTimeout(() => {",
      "    for (const pipe of [process.stdout,process.stderr]) pipe.write(key.subarray(1));",
      "    process.stdout.write(Buffer.alloc(9*1024*1024, 97));",
      "    process.exitCode=23;",
      "  }, 20);",
      "});",
    ].join("\n"),
  );
  const out: Buffer[] = [],
    err: Buffer[] = [];
  const closed = once(child, "close");
  try {
    child.stdout.on("data", (chunk) => out.push(chunk));
    child.stderr.on("data", (chunk) => err.push(chunk));
    await once(child.stdout, "data");
    expect(Buffer.concat(out).toString()).toBe("ready\n");
    child.stdin.end("go");
    expect(await closed).toEqual([23, null]);
    const stdout = Buffer.concat(out);
    const prefix = "ready\n[hidden]";
    expect(stdout.length).toBe(prefix.length + 9 * 1024 * 1024);
    expect(stdout.subarray(0, prefix.length).toString()).toBe(prefix);
    expect(Buffer.concat(err).toString()).toBe("[hidden]");
  } finally {
    child.kill();
  }
}, 30000);

it.skipIf(process.platform === "win32")(
  "forwards a termination signal to the running program",
  async () => {
    const child = fixture(
      "process.on('SIGTERM', () => process.exit(42)); process.stdout.write('ready'); setInterval(() => {}, 1000).unref(); setTimeout(() => process.exit(1), 15000);",
    );
    const closed = once(child, "close");
    try {
      await once(child.stdout, "data");
      child.kill("SIGTERM");
      expect(await closed).toEqual([42, null]);
    } finally {
      child.kill();
    }
  },
  30000,
);
