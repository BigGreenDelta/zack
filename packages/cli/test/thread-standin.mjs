#!/usr/bin/env node
import {
  appendFileSync,
  existsSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { readPrompt } from "./line-input.mjs";

const args = process.argv.slice(2);
if (args.includes("--help")) {
  console.log(
    "--restricted --strict-mcp-config --setting-sources --permission-prompts --tools",
  );
  process.exit(0);
}
const flag = (name) => args[args.indexOf(name) + 1];
const say = (row) => console.log(JSON.stringify(row));
const codex = args[0] === "exec";
const resumed = args.includes(codex ? "resume" : "--resume");
const session = codex
  ? resumed
    ? args.at(-2)
    : crypto.randomUUID()
  : flag(resumed ? "--resume" : "--session-id");

const message = join(process.env.HOME, process.env.ZACK_LINE_MESSAGE);
const init = {
  type: "system",
  subtype: "init",
  tools: flag("--tools").split(","),
  permissionMode: "dontAsk",
};
const pending = [];
const prompt = await readPrompt(args, (row) => {
  const text = row.message.content;
  appendFileSync(`${message}.added`, `${JSON.stringify(text)}\n`);
  say({ type: "command_lifecycle", state: "queued", command_uuid: row.uuid });
  if (text === "No replay") {
    say({ ...row, isReplay: false });
    say({ ...row, isReplay: true, uuid: crypto.randomUUID() });
    return;
  }
  if (prompt.includes("Drain after result")) {
    pending.push(row);
    return;
  }
  say({ ...row, isReplay: true });
  if (text === "Repeat replay") say({ ...row, isReplay: true });
  if (text.includes("private caption"))
    say({
      type: "assistant",
      message: {
        content: [
          { type: "text", text: "private bytes" },
          {
            type: "tool_use",
            name: "Read",
            input: { file_path: "private.pdf" },
          },
        ],
      },
    });
});
const turn = prompt.match(/(turn-[0-9a-f-]+)\/send\.json/)?.[1];
const parent = process.ppid;
appendFileSync(
  message,
  `${JSON.stringify({
    session,
    streaming: args.includes("--input-format"),
    prompt,
    resumed,
    turn,
    cwd: process.cwd(),
    interrupted: prompt.includes("was cut off"),
  })}\n`,
);
say(codex ? { type: "thread.started", thread_id: session } : init);
const path = prompt.match(/turn-[\w-]+\/questions\.json/)?.[0];
if (path && prompt.includes("Ask twice") && !prompt.includes("was cut off")) {
  const options = [{ label: "Today" }, { label: "Tomorrow" }];
  writeFileSync(
    path,
    JSON.stringify([
      { prompt: "When?", options },
      { prompt: "Backup day?", options },
    ]),
  );
  writeFileSync(`${message}.asked`, "");
}
if (prompt.includes("Hold here")) {
  while (!existsSync(`${message}.go`)) {
    if (parent !== process.ppid) process.exit(0);
    await sleep(30);
  }
}
if (prompt.includes("Return private file")) {
  const path = join(turn, "copy.pdf");
  writeFileSync(path, readFileSync(join(turn, "in", "01.pdf")));
  writeFileSync(join(turn, "send.json"), JSON.stringify({ path }));
}
if (prompt.includes("Crash on release")) process.exit(1);
if (codex) {
  say({
    type: "item.completed",
    item: { type: "agent_message", text: "Done" },
  });
  say({ type: "turn.completed" });
  process.exit(0);
}
say({ type: "result", is_error: false, result: "Done" });
if (pending.length) {
  if (!process.stdin.readableEnded)
    await new Promise((resolve) => process.stdin.once("end", resolve));
  say(init);
  for (const row of pending) say({ ...row, isReplay: true });
  if (prompt.includes("Fail late")) {
    say({ type: "result", is_error: true, result: "private usage limit" });
    process.exit(1);
  }
  if (prompt.includes("Exit late")) process.exit(0);
  say({ type: "result", is_error: false, result: "Also done" });
}
