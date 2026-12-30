import { manifest } from "@zack/core";
import { expect, it } from "vitest";
import { readBundledDoc } from "../../core/src/docs.ts";
import { commandTree, parseInput } from "./commands.ts";

const commands = commandTree(manifest);
const command = (path: string) => {
  const found = commands.find((c) => c.path.join(" ") === path);
  if (!found) throw new Error(`No command ${path}`);
  return found;
};

it("takes the owner's choice as a flag", async () => {
  const read = async (...args: string[]) =>
    (await parseInput(command("task expiry"), args, async () => "")).input;
  expect(await read("--never")).toEqual({ never: true });
  expect(await read("--never", "false")).toEqual({ never: false });
});

it("promises an expiry in help and guide only where tasks expire", () => {
  const summary = (name: string) =>
    manifest.find((op) => op.name === name)?.summary;
  expect(summary("task.extend")).toContain("where tasks expire");
  expect(summary("sweep")).toContain("where tasks expire");
  const guide = readBundledDoc("tasks");
  expect(guide).toContain("Where tasks expire, which is the default");
  expect(guide).toContain("`tasksNeverExpire`");
});
