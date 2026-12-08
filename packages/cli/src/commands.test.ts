import { manifest } from "@zack/core";
import { expect, it } from "vitest";
import { commandExample, commandTree, parseInput } from "./commands.ts";

const commands = commandTree(manifest);
const command = (path: string) => {
  const found = commands.find((c) => c.path.join(" ") === path);
  if (!found) throw new Error(`No command ${path}`);
  return found;
};

it("writes a project.create example the parser reads back as a name", async () => {
  const create = command("project create");
  const example = commandExample(create);
  expect(example).toContain("--name");
  const args = (example.match(/"[^"]*"|\S+/g) ?? [])
    .slice(3)
    .map((part) => part.replace(/^"|"$/g, ""));
  const { input } = await parseInput(create, args, async () => "");
  expect(input).toMatchObject({ name: expect.any(String) });
  expect(input).not.toHaveProperty("slug");
  // The explicit form still works: a slug, then a name.
  const explicit = await parseInput(
    create,
    ["team", "Team", "--tier", "firma"],
    async () => "",
  );
  expect(explicit.input).toMatchObject({ slug: "team", name: "Team" });
});
