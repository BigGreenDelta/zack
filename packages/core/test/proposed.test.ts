import { expect, it } from "vitest";
import { commandTree, parseInput } from "../../cli/src/commands.ts";
import { manifest } from "../src/index.ts";

it.each(["draft", "proposed", "Entwurf", "Vorgeschlagen"])(
  "accepts %s as a task status without rewriting title text",
  async (word) => {
    const commands = commandTree(manifest);
    const parse = async (name: string, ...args: string[]) => {
      const command = commands.find((cmd) => cmd.op.name === name);
      if (!command) throw new Error(name);
      return (await parseInput(command, args, async () => "")).input;
    };
    expect(
      await parse("task.create", "--title", word, "--status", word),
    ).toEqual({
      title: word,
      status: "draft",
    });
    expect(await parse("task.list", "--statuses", word)).toEqual({
      statuses: ["draft"],
    });
  },
);
