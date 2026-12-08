import { fromJsonSchema } from "@modelcontextprotocol/server";
import { manifest, operations } from "@zack/core";
import { describe, expect, it } from "vitest";
import { bundledDocs } from "../../core/src/docs.ts";
import { groupedTools } from "../../core/src/tools.ts";
import { builtins } from "./builtins.ts";
import { commandTree, parseInput } from "./commands.ts";

const docs = bundledDocs();
const commands = commandTree(manifest);
const ops = new Map(operations.map((op) => [op.name as string, op]));
const tools = new Map(groupedTools(manifest).map((tool) => [tool.name, tool]));
const words = (value: string) =>
  [...value.matchAll(/"([^"]*)"|'([^']*)'|([^\s]+)/g)].map(
    ([, double, single, plain]) => double ?? single ?? plain,
  );

it("requires a bundled guide for each registry area", () => {
  const covered = new Set(
    [...docs.values()].flatMap(({ markdown }) =>
      [...markdown.matchAll(/<!-- operations: ([\w. -]+) -->/g)].flatMap(
        ([, groups]) => groups.split(/\s+/),
      ),
    ),
  );
  for (const area of new Set(manifest.map(({ name }) => name.split(".")[0]))) {
    expect(
      covered,
      `Add a bundled guide with <!-- operations: ${area} --> for the ${area} area.`,
    ).toContain(area);
  }
  const references = new Set(
    [
      ...(docs
        .get("skill")
        ?.markdown.matchAll(/\]\(references\/([a-z-]+)\.md\)/g) ?? []),
    ].map(([, file]) => file),
  );
  for (const file of references)
    expect(docs.has(`skill/${file}`), `Missing skill reference ${file}.`).toBe(
      true,
    );
  for (const { name, markdown } of docs.values()) {
    if (
      name === "setup" ||
      name === "extraction" ||
      !markdown.includes("<!-- operations:")
    )
      continue;
    expect(
      references.has(name),
      `Link references/${name}.md from SKILL.md for the ${name} guide.`,
    ).toBe(true);
  }
});

describe.each([...docs.values()])(
  "bundled guide $name",
  ({ name, markdown }) => {
    it("uses registered CLI commands and arguments", async () => {
      for (const [, example] of markdown.matchAll(
        /`(?:ZACK_URL=\S+ )?zack ([^`\n]+)`/g,
      )) {
        const parts = words(example);
        if (parts[0] === "--help" || parts[0] === "--version") continue;
        if (Object.hasOwn(builtins, parts[0])) {
          const { usage } = builtins[parts[0] as keyof typeof builtins];
          const flags = new Set(usage.match(/--[a-z][a-z-]*/g));
          for (const flag of parts.filter((part) => part.startsWith("--")))
            expect(
              flags.has(flag),
              `${name}: Unknown CLI flag in zack ${example}.`,
            ).toBe(true);
          if (parts[0] === "skills")
            expect(
              usage.split(" ")[1].split("|"),
              `${name}: Unknown skills subcommand.`,
            ).toContain(parts[1]);
          continue;
        }
        const command = commands.find(({ path }) =>
          path.every((part, i) => parts[i] === part),
        );
        expect(
          command,
          `${name}: Unknown CLI command zack ${example}`,
        ).toBeDefined();
        if (!command) continue;
        const { input } = await parseInput(
          command,
          parts.slice(command.path.length),
          async () => "",
        );
        const op = ops.get(command.op.name);
        const parsed = op?.input.safeParse(input);
        if (parsed && !parsed.success)
          throw new Error(`${name}: zack ${example}: ${parsed.error.message}`);
      }
    });

    it("uses registered REST operations and MCP actions with valid fields", async () => {
      for (const [, toolName] of markdown.matchAll(/`(zack_[a-z][a-z0-9_]*)`/g))
        expect(
          tools.has(toolName),
          `${name}: Unknown MCP tool ${toolName}.`,
        ).toBe(true);

      for (const [, toolName, json] of markdown.matchAll(
        /`(zack_[a-z][a-z0-9_]*)` with `(\{[^`\n]+\})`/g,
      )) {
        const tool = tools.get(toolName);
        if (!tool) continue;
        const advertised = await fromJsonSchema(tool.inputSchema)[
          "~standard"
        ].validate(JSON.parse(json));
        expect(
          advertised.issues,
          `${name}: rejected by advertised schema: ${toolName} ${json}`,
        ).toBeUndefined();
        await expect(
          tool.resolve(JSON.parse(json)),
          `${name}: ${toolName} ${json}`,
        ).resolves.toBeDefined();
      }
      for (const [, opName, json] of markdown.matchAll(
        /POST `?\/api\/v1\/op\/([\w.]+)`?(?: with `(\{[^`\n]+\})`)?/g,
      )) {
        const op = ops.get(opName);
        expect(op, `${name}: Unknown REST operation ${opName}.`).toBeDefined();
        if (json)
          expect(
            op?.input.safeParse(JSON.parse(json)).success,
            `${name}: ${opName} ${json}`,
          ).toBe(true);
      }
      if (
        !name.includes("/") &&
        !["slack", "extraction", "setup"].includes(name)
      ) {
        for (const [, opName] of markdown.matchAll(/`([a-z]+\.[a-z_]+)`/g))
          expect(ops.has(opName), `${name}: Unknown operation ${opName}.`).toBe(
            true,
          );
      }
    });
  },
);
