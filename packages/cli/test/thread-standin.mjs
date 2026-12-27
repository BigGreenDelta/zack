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
const resumed = args.includes("--resume");
const session = flag(resumed ? "--resume" : "--session-id");
const prompt = await readPrompt(args);
const message = join(process.env.HOME, process.env.ZACK_LINE_MESSAGE);
const turn = prompt.match(/(turn-[0-9a-f-]+)\/send\.json/)?.[1];
const parent = process.ppid;
appendFileSync(
  message,
  `${JSON.stringify({
    session,
    resumed,
    turn,
    cwd: process.cwd(),
    interrupted: prompt.includes("was cut off"),
  })}\n`,
);
say({
  type: "system",
  subtype: "init",
  tools: flag("--tools").split(","),
  permissionMode: "dontAsk",
});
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
say({ type: "result", is_error: false, result: "Done" });
