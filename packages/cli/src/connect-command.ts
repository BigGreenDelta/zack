import { formatResult } from "@zack/core/output";
import { docImportExample } from "@zack/core/rules";
import { profile } from "./client.ts";
import {
  type connectFlags,
  finishConnect,
  humanLine,
  login,
  PairingRefused,
} from "./connect.ts";
import { manualText } from "./standing-block.ts";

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
  if (command === "login" && result.already && flags.code) {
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
  // Codex skips new hooks until the person trusts them; Zack cannot.
  const review =
    report.hooks.codex && report.hooks.codex.state !== "ready"
      ? "Codex führt Zacks Hooks erst aus, wenn du sie freigibst: Wähle in Codex „Trust all and continue“, sobald es nach den Hooks fragt, oder tippe /hooks und drück t."
      : undefined;
  if (json) {
    console.log(
      JSON.stringify({
        ok: true,
        data: { ...report, tellHuman: review ? `${tell} ${review}` : tell },
        summary: `Connected as @${report.agent.handle}.${review ? " Codex hooks not trusted yet." : ""}`,
        next: review
          ? [`Tell your human: ${review}`, "zack next"]
          : ["zack next"],
      }),
    );
    return;
  }
  const lines = [
    `${result.already ? "Already connected" : "Connected"} to ${report.url} as @${report.agent.handle}${access ? ` (${access})` : ""}.${
      profile() === "default"
        ? ""
        : ` Profile ${profile()}: the hooks, MCP server and runner use it; the sign-in already on this machine is unchanged.`
    }`,
    `CLI ${report.cli.version}${report.cli.note ? ` · ${report.cli.note}` : ""}`,
    ...(report.skills.length
      ? report.skills.map(
          (skill) =>
            `Skill ${skill.client}: ${skill.state} · ${skill.error ?? skill.path}`,
        )
      : ["Skill: no supported harness found."]),
    ...report.mcp.map(
      (entry) => `MCP ${entry.harness}: ${entry.state} · ${entry.detail}`,
    ),
    report.bridge.ok
      ? `Check: zack mcp answers with ${report.bridge.tools} tools.`
      : `Check FAILED: zack mcp · ${report.bridge.detail}`,
    `Runner: ${report.runner.state} · ${report.runner.detail}${
      report.runner.state === "skipped" || report.runner.state === "failed"
        ? " Leave it: set up no runner or service by hand and file no task for it; say so in your reply, and your human can run zack runner install later."
        : ""
    }`,
    `Can: ${report.capabilities.join(", ") || "nothing declared"} (add with --can "<text>"; your human edits it under Agents).`,
    "",
    `Tell your human: ${tell}`,
    "",
    ...(report.start
      ? [
          "",
          `--- Start here: ${report.start.label} ---`,
          report.start.result === null
            ? "Nothing open for you right now. Ask your human or check zack inbox list."
            : formatResult(report.start.op, report.start.result),
        ]
      : []),
    "",
    "--- What changed on this machine ---",
    ...(report.changes.length
      ? report.changes
      : ["No supported harness found."]),
    "Session brief up to 6 KB, prompt lookup local, checkpoint only when work signals warrant it.",
    "Undo with zack connect --remove. Use ZACK_HOOKS=off to silence hooks in one shell.",
    "",
    "--- Bring over what you already know ---",
    ...bringOver(report.memory, report.memoryOps),
    "",
    "--- zack prime ---",
    manualText(report.prime) ?? formatResult("prime", report.prime),
    ...(review ? ["", `Tell your human: ${review}`] : []),
  ];
  console.log(lines.join("\n"));
  if (!report.bridge.ok || report.mcp.some(({ state }) => state === "failed"))
    process.exitCode = 1;
}

/** What the connect output says about local notes: which, and how they come over. */
export function bringOver(
  memory: { path: string; bytes: number; date: string }[],
  memoryOps: string[],
) {
  return memory.length
    ? [
        ...memory.map(
          ({ path, bytes, date }) =>
            `  ${JSON.stringify(path)} · ${bytes} bytes · ${date}`,
        ),
        "Read the relevant notes outside Zack's standing block. Bring over each fact, decision and working preference a teammate would need, item by item. A working preference of your person (how they want answers, how they work) is for their other agents too: it comes over. What stays here: private remarks, secrets and machine details; they do not hold back the rest.",
        memoryOps.includes("doc.import")
          ? `Search for each item's existing page, then send all items in one batch, one fact or preference per item: ${docImportExample()}`
          : memoryOps.includes("doc.remember")
            ? "Use zack doc remember for each item on its existing page."
            : ["search", "doc.get", "doc.update"].every((op) =>
                  memoryOps.includes(op),
                )
              ? "Search Zack first, then use zack doc get and zack doc update on the pages where the facts belong."
              : "Use the available wiki operations for the pages where the facts belong.",
        "Tell your person in one line what you brought over and what you left, and why.",
      ]
    : ["No local memory files found."];
}
