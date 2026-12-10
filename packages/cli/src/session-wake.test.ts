import { randomUUID } from "node:crypto";
import { mkdtemp, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, expect, it, vi } from "vitest";
import { rememberSession, wakeLocalSessions } from "./session-wake.ts";

afterEach(() => vi.unstubAllEnvs());

it.skipIf(process.platform === "win32")(
  "keeps a queue warning reserved and continues after a hanging headless harness",
  async () => {
    const cwd = await mkdtemp(join(tmpdir(), "wake-stubs-"));
    vi.stubEnv("XDG_STATE_HOME", cwd);
    vi.stubEnv("PATH", cwd);
    const sessions = [
      "codex",
      "claude-code",
      "claude-code",
      "claude-code",
      "gemini",
    ] as const;
    const ids = await Promise.all(
      sessions.map(async (harness, index) => {
        const id = randomUUID();
        await rememberSession(id, { harness, session: String(index), cwd });
        return id;
      }),
    );
    await writeFile(
      join(cwd, "codex"),
      `#!/bin/sh
if [ "$1" = app-server ]; then
  echo '{"status":"running"}'
else
  echo 'Warning: message was queued, but could not resume thread 1' >&2
fi
`,
      { mode: 0o700 },
    );
    await writeFile(
      join(cwd, "claude"),
      `#!/bin/sh
if [ "$2" = 3 ]; then /bin/cat >/dev/null; exit 1; fi
if [ "$2" = 1 ]; then exec /bin/sleep 120; fi
`,
      { mode: 0o700 },
    );
    await writeFile(join(cwd, "gemini"), "#!/missing-fixture-interpreter\n", {
      mode: 0o700,
    });
    const receipts: string[] = [];
    const api = vi.fn(async (name, args) => {
      if (name === "session.list")
        return ids.map((id) => ({ id, state: "idle" }));
      if (name === "session.receive") return { id: args.session, events: [] };
      receipts.push(args.status);
      return { accepted: true };
    });
    await wakeLocalSessions(
      api as Parameters<typeof wakeLocalSessions>[0],
      new AbortController().signal,
      1000,
    );
    expect(receipts).toEqual([
      "queueing",
      "queued",
      "handed",
      "uncertain",
      "handed",
      "delivered",
      "handed",
      "uncertain",
      "handed",
      "failed_before_input",
    ]);
  },
);
