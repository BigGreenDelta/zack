import { formatResult } from "@zack/core/output";
import { profile } from "./client.ts";
import {
  type connectFlags,
  finishConnect,
  humanLine,
  login,
  PairingRefused,
} from "./connect.ts";

const accessText: Record<string, string> = {
  read: "nur lesen",
  work: "mitarbeiten",
  admin: "alles, auch löschen",
};

const clock = (iso: string) =>
  new Date(iso).toLocaleTimeString("de-DE", {
    hour: "2-digit",
    minute: "2-digit",
  });

/**
 * `zack login` signs in; `zack connect` also sets up the CLI, skill and MCP
 * server for every harness found and ends with `prime`. Without a terminal
 * the first run prints the approval link and exits with code 10; the next
 * run waits for the approval.
 */
export async function connectCommand(
  command: "login" | "connect",
  flags: ReturnType<typeof connectFlags>,
  json: boolean,
) {
  const tty = !!process.stdout.isTTY && !!process.stdin.isTTY;
  let result: Awaited<ReturnType<typeof login>>;
  try {
    result = await login({
      ...flags,
      wait: flags.wait ?? (tty ? 600 : 100),
      // Agent harnesses show output only after exit: hand over the link first.
      printFirst: !tty && flags.wait === undefined,
      onPending(pending, fresh) {
        if (json) return;
        const code = `${pending.userCode.slice(0, 4)}-${pending.userCode.slice(4)}`;
        if (tty)
          process.stderr.write(
            `Open this link and approve the connection:\n  ${pending.verificationUri}\n  Code ${code}\nWaiting …\n`,
          );
        else if (!fresh || flags.wait)
          // Visible even if the harness stops this command while it waits.
          process.stderr.write(
            `Waiting for approval at ${pending.verificationUri} (code ${code}) …\n`,
          );
      },
    });
  } catch (error) {
    if (!(error instanceof PairingRefused)) throw error;
    // One sentence for the human; never a token prompt as a fallback.
    if (json)
      console.log(
        JSON.stringify({
          ok: false,
          data: { tellHuman: error.message },
          summary: "Not connected: the pairing code did not work.",
          next: [],
        }),
      );
    else
      console.log(`NOT CONNECTED. Tell your human exactly this sentence, then stop:

  ${error.message}

Do not ask for a token, password or code, and do not retry with the same link.`);
    process.exitCode = 2;
    return;
  }
  if (result.state === "pending") {
    const message = humanLine(result.link);
    if (json)
      console.log(
        JSON.stringify({
          ok: false,
          data: { ...result, tellHuman: message },
          summary: "Waiting for your human to approve the connection.",
          next: [`zack ${command}`],
        }),
      );
    else
      console.log(`NOT CONNECTED YET. Your human approves this connection in Zack.

Send your human exactly this, then end your turn and wait for their reply:

  ${message}
  (Code ${result.code}, gültig bis ${clock(result.expiresAt)})

When they answer, run \`zack ${command}\` again. It finishes the setup (or waits up to 100 s).
Never ask your human for a password, API key or code.`);
    process.exitCode = 10;
    return;
  }
  const { actor } = result;
  const access = actor.connection?.access;
  if (result.already && flags.code) {
    const text = `Already connected to ${result.credentials.url} as @${actor.handle}${access ? ` (${access})` : ""}. Nothing to do; the code from the prompt stays unused.`;
    console.log(
      json
        ? JSON.stringify({
            ok: true,
            data: { url: result.credentials.url, agent: actor, already: true },
            summary: text,
            next: ["zack prime --since last"],
          })
        : `${text}\n\nTell your human: Ich bin schon mit Zack verbunden (@${actor.handle}).`,
    );
    return;
  }
  if (command === "login") {
    const text = `Connected to ${result.credentials.url} as @${actor.handle}${access ? ` (${access})` : ""}.`;
    console.log(
      json
        ? JSON.stringify({
            ok: true,
            data: { url: result.credentials.url, agent: actor },
            summary: text,
            next: ["zack prime --since last"],
          })
        : text,
    );
    return;
  }
  const report = await finishConnect(result, {
    start: flags.start,
    runner: flags.runner,
  });
  const mcpReady = report.mcp.filter(({ state }) =>
    ["added", "current"].includes(state),
  );
  const tell = `Verbunden mit Zack als @${report.agent.handle}${access ? ` (${accessText[access] ?? access})` : ""}.${
    mcpReady.some(({ state }) => state === "added")
      ? " Die Zack-Tools gibt es in neuen Sitzungen; bis dahin nutze ich die zack-Kommandozeile."
      : ""
  } Trennen oder Rechte ändern: Zack → Agents.`;
  if (json) {
    console.log(
      JSON.stringify({
        ok: true,
        data: { ...report, tellHuman: tell },
        summary: `Connected as @${report.agent.handle}.`,
        next: ["zack next"],
      }),
    );
    return;
  }
  const lines = [
    `Connected to ${report.url} as @${report.agent.handle}${access ? ` (${access})` : ""}.${
      profile() === "default"
        ? ""
        : ` Profile ${profile()}: the MCP server and runner use it; the sign-in already on this machine is unchanged.`
    }`,
    `CLI ${report.cli.version}${report.cli.note ? ` · ${report.cli.note}` : ""}`,
    ...(report.skills.length
      ? report.skills.map(
          (skill) =>
            `Skill ${skill.client}: ${skill.state} · ${skill.error ?? skill.path}`,
        )
      : [
          "Skill: no Claude Code, Codex or Cursor found. Run zack skills install --client <client> if you use one.",
        ]),
    ...report.mcp.map(
      (entry) => `MCP ${entry.harness}: ${entry.state} · ${entry.detail}`,
    ),
    report.bridge.ok
      ? `Check: zack mcp answers with ${report.bridge.tools} tools.`
      : `Check FAILED: zack mcp · ${report.bridge.detail}`,
    `Runner: ${report.runner.state} · ${report.runner.detail}${
      report.runner.state === "skipped" || report.runner.state === "failed"
        ? " Leave it: do not set up a runner or service by hand; your human can run zack runner install later."
        : ""
    }`,
    `Can: ${report.capabilities.join(", ") || "nothing declared"} (add with --can "<text>"; your human edits it under Agents).`,
    "",
    `Tell your human: ${tell}`,
    "",
    "--- zack prime ---",
    formatResult("prime", report.prime),
    ...(report.start
      ? [
          "",
          `--- Start here: ${report.start.label} ---`,
          report.start.result === null
            ? "Nothing open for you right now. Ask your human or check zack inbox list."
            : formatResult(report.start.op, report.start.result),
        ]
      : []),
  ];
  console.log(lines.join("\n"));
  if (!report.bridge.ok || report.mcp.some(({ state }) => state === "failed"))
    process.exitCode = 1;
}
