import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  operations,
  parseFrontmatter,
  skillSetBundle,
  skillSetDigest,
} from "@zack/core";
import { afterEach, describe, expect, it, vi } from "vitest";
import { bundledDoc, bundledDocs } from "../../core/src/docs.ts";
import {
  changeSkillSet,
  inspectSkillSet,
  listSkillSet,
  type SkillSetClient,
  skillSetClients,
} from "./skill-set.ts";
import { upcomingSkillOperations } from "./skill-set-allowlist.ts";
import { runSkillsCommand } from "./skills-command.ts";

/** Hard byte cap per SKILL.md so no harness silently truncates tail instructions. */
const SKILL_MAX_BYTES = 4096;

const registeredOps = new Set<string>(operations.map((op) => op.name));
const fileExtensions = new Set([
  "cjs",
  "html",
  "js",
  "json",
  "md",
  "mjs",
  "sh",
  "sql",
  "toml",
  "ts",
  "txt",
  "yaml",
  "yml",
]);

describe("bundled skill set guards", () => {
  const bundle = skillSetBundle("1.0.0");
  const docs = bundledDocs();

  it("ships all skills with valid front matter, top-loaded stop rules, and under the byte cap", () => {
    const names = Object.keys(bundle.skills).sort();
    expect(names).toEqual([
      "zack",
      "zack-catchup",
      "zack-handoff",
      "zack-idea",
      "zack-learn",
      "zack-orchestrate",
      "zack-plan",
      "zack-review",
      "zack-ship",
      "zack-takeover",
      "zack-work",
    ]);

    for (const [name, entry] of Object.entries(bundle.skills)) {
      const markdown = entry.files["SKILL.md"];
      const bytes = Buffer.byteLength(markdown, "utf8");
      expect(
        bytes,
        `${name} exceeds ${SKILL_MAX_BYTES}-byte cap (${bytes} B).`,
      ).toBeLessThanOrEqual(SKILL_MAX_BYTES);

      const { meta, body } = parseFrontmatter(markdown);
      expect(meta.name, `${name}: frontmatter name mismatch`).toBe(name);
      expect(
        meta.description?.trim().length,
        `${name}: missing description`,
      ).toBeGreaterThan(20);
      expect(
        body.indexOf("## Stop rules"),
        `${name}: stop rules must sit near the top of the skill`,
      ).toBeGreaterThanOrEqual(0);
      expect(
        body.indexOf("## Stop rules"),
        `${name}: stop rules must sit near the top of the skill`,
      ).toBeLessThan(200);

      // Harness-agnostic: no hardcoded model slugs.
      expect(markdown).not.toMatch(
        /\b(?:claude-(?:3|4|5|sonnet|opus|haiku)|gpt-(?:4|5)|o1-mini|o3-mini|gemini-(?:1|2|3))\b/i,
      );
    }
  });

  it("references only registered operations or explicitly allow-listed upcoming operations", () => {
    const seenUpcoming = new Set<string>();
    for (const [name, entry] of Object.entries(bundle.skills)) {
      const markdown = entry.files["SKILL.md"];
      for (const [, token] of markdown.matchAll(
        /`([a-z][a-z0-9_]*(?:\.[a-z][a-z0-9_-]*)+)`/g,
      )) {
        const ext = token.split(".").pop() ?? "";
        if (fileExtensions.has(ext)) continue;
        const allowed =
          registeredOps.has(token) || upcomingSkillOperations.has(token);
        expect(
          allowed,
          `${name}: unknown operation \`${token}\` (neither in registry nor in allow-list).`,
        ).toBe(true);
        if (upcomingSkillOperations.has(token)) seenUpcoming.add(token);
      }
    }
    // Keep the allow-list exact: every allow-listed name is actually used.
    expect([...seenUpcoming].sort()).toEqual(
      [...upcomingSkillOperations].sort(),
    );
  });

  it("ships 8-12 valid starter prompts and serves all skills and prompts via bundledDocs", () => {
    const promptNames = Object.keys(bundle.prompts).sort();
    expect(promptNames.length).toBeGreaterThanOrEqual(8);
    expect(promptNames.length).toBeLessThanOrEqual(12);

    for (const [slug, entry] of Object.entries(bundle.prompts)) {
      const { meta, body } = parseFrontmatter(entry.markdown);
      expect(
        meta.title?.trim().length,
        `${slug}: missing title`,
      ).toBeGreaterThan(3);
      expect(
        meta.when_to_use?.trim().length,
        `${slug}: missing when_to_use`,
      ).toBeGreaterThan(10);
      expect(body.trim().length, `${slug}: empty prompt body`).toBeGreaterThan(
        30,
      );
      expect(docs.has(`prompt/${slug}`), `docs missing prompt/${slug}`).toBe(
        true,
      );
      expect(bundledDoc(`prompt/${slug}`)?.title).toBe(entry.title);
    }

    for (const name of Object.keys(bundle.skills)) {
      const docKey = name === "zack" ? "skill" : `skills/${name}`;
      expect(docs.has(docKey), `docs missing ${docKey}`).toBe(true);
    }
  });

  it("computes a bundle digest covering every skill file, reference, and prompt", () => {
    const baseDigest = skillSetDigest(bundle.skills, bundle.prompts);
    expect(bundle.version).toBe(`1.0.0.${baseDigest}`);

    // Mutating any single skill file changes the digest.
    for (const [skillName, entry] of Object.entries(bundle.skills)) {
      for (const file of Object.keys(entry.files)) {
        const mutated = structuredClone(bundle.skills);
        mutated[skillName].files[file] += "\n";
        expect(
          skillSetDigest(mutated, bundle.prompts),
          `digest ignored change in ${skillName}/${file}`,
        ).not.toBe(baseDigest);
      }
    }

    // Mutating any single prompt changes the digest.
    for (const promptName of Object.keys(bundle.prompts)) {
      const mutatedPrompts = structuredClone(bundle.prompts);
      mutatedPrompts[promptName].markdown += "\n";
      expect(
        skillSetDigest(bundle.skills, mutatedPrompts),
        `digest ignored change in prompt ${promptName}`,
      ).not.toBe(baseDigest);
    }
  });
});

describe("skill-set ledger installer", () => {
  const tempDirs: string[] = [];
  const origHome = process.env.HOME;
  const origClaude = process.env.CLAUDE_CONFIG_DIR;
  const origCodex = process.env.CODEX_HOME;
  const origGemini = process.env.GEMINI_CLI_HOME;
  const origXdg = process.env.XDG_CONFIG_HOME;
  const origUrl = process.env.ZACK_URL;

  async function withTempHome() {
    const home = await mkdtemp(join(tmpdir(), "zack-skills-home-"));
    tempDirs.push(home);
    process.env.HOME = home;
    delete process.env.CLAUDE_CONFIG_DIR;
    delete process.env.CODEX_HOME;
    delete process.env.GEMINI_CLI_HOME;
    process.env.XDG_CONFIG_HOME = join(home, ".config");
    return home;
  }

  function makeBundle(
    versionPrefix: string,
    skills: Record<string, Record<string, string>>,
    prompts: Record<string, string> = {},
  ) {
    const skillEntries = Object.fromEntries(
      Object.entries(skills).map(([name, files]) => [
        name,
        { name, description: `Description for ${name}`, files },
      ]),
    );
    const promptEntries = Object.fromEntries(
      Object.entries(prompts).map(([name, markdown]) => [
        name,
        { name, title: `Prompt ${name}`, whenToUse: "When needed", markdown },
      ]),
    );
    const digest = skillSetDigest(skillEntries, promptEntries);
    return {
      version: `${versionPrefix}.${digest}`,
      skills: skillEntries,
      prompts: promptEntries,
    };
  }

  afterEach(async () => {
    vi.unstubAllGlobals();
    process.env.HOME = origHome;
    if (origClaude === undefined) delete process.env.CLAUDE_CONFIG_DIR;
    else process.env.CLAUDE_CONFIG_DIR = origClaude;
    if (origCodex === undefined) delete process.env.CODEX_HOME;
    else process.env.CODEX_HOME = origCodex;
    if (origGemini === undefined) delete process.env.GEMINI_CLI_HOME;
    else process.env.GEMINI_CLI_HOME = origGemini;
    if (origXdg === undefined) delete process.env.XDG_CONFIG_HOME;
    else process.env.XDG_CONFIG_HOME = origXdg;
    if (origUrl === undefined) delete process.env.ZACK_URL;
    else process.env.ZACK_URL = origUrl;
    while (tempDirs.length > 0) {
      const dir = tempDirs.pop();
      if (dir) await rm(dir, { recursive: true, force: true });
    }
  });

  it("installs to all four clients, updates untouched files, preserves user-edited files, removes dropped skills, and uninstalls cleanly", async () => {
    const home = await withTempHome();
    const origin = "https://zack.example.test";
    let currentBundle = makeBundle(
      "1.0.0",
      {
        zack: {
          "SKILL.md": "# Zack v1\n",
          "references/tasks.md": "Tasks v1\n",
        },
        "zack-plan": { "SKILL.md": "# Plan v1\n" },
        "zack-old": { "SKILL.md": "# Old v1\n" },
      },
      {
        "deepen-prompt": "---\ntitle: Deepen\nwhen_to_use: Always\n---\nBody\n",
      },
    );

    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url === `${origin}/skills/manifest.json`)
          return Response.json(currentBundle);
        return new Response("not found", { status: 404 });
      }),
    );

    // 1. Fresh install across Claude Code, Codex, Cursor, Gemini.
    const installed = await changeSkillSet("install", origin, skillSetClients);
    expect(installed.map((r) => [r.client, r.state])).toEqual([
      ["claude-code", "installed"],
      ["codex", "installed"],
      ["cursor", "installed"],
      ["gemini", "installed"],
    ]);

    const claudeDir = join(home, ".claude", "skills");
    const geminiDir = join(home, ".gemini", "skills");
    expect(await readFile(join(claudeDir, "zack", "SKILL.md"), "utf8")).toBe(
      "# Zack v1\n",
    );
    expect(
      await readFile(join(geminiDir, "zack-plan", "SKILL.md"), "utf8"),
    ).toBe("# Plan v1\n");

    // 2. --list inspects all skills, prompts, and client statuses.
    const listed = await listSkillSet(origin);
    expect(listed.skills.map((s) => s.name)).toEqual([
      "zack",
      "zack-old",
      "zack-plan",
    ]);
    expect(listed.prompts.map((p) => p.name)).toEqual(["deepen-prompt"]);
    expect(listed.clients.every((c) => c.state === "current")).toBe(true);

    // 3. User modifies zack-plan/SKILL.md in Claude Code; server updates zack and drops zack-old.
    const userEditedPath = join(claudeDir, "zack-plan", "SKILL.md");
    await writeFile(userEditedPath, "# My custom local plan\n");

    currentBundle = makeBundle(
      "1.1.0",
      {
        zack: {
          "SKILL.md": "# Zack v2\n",
          "references/tasks.md": "Tasks v2\n",
        },
        "zack-plan": { "SKILL.md": "# Plan v2\n" },
      },
      {
        "deepen-prompt": "---\ntitle: Deepen\nwhen_to_use: Always\n---\nBody\n",
      },
    );

    const updated = await changeSkillSet("update", origin, ["claude-code"]);
    expect(updated[0].state).toBe("updated");
    // Untouched files updated.
    expect(await readFile(join(claudeDir, "zack", "SKILL.md"), "utf8")).toBe(
      "# Zack v2\n",
    );
    expect(
      await readFile(join(claudeDir, "zack", "references", "tasks.md"), "utf8"),
    ).toBe("Tasks v2\n");
    // User-changed file preserved and reported.
    expect(await readFile(userEditedPath, "utf8")).toBe(
      "# My custom local plan\n",
    );
    expect(updated[0].modified).toEqual([userEditedPath]);
    // Skill that left the set was removed.
    expect(updated[0].removed).toEqual([
      join(claudeDir, "zack-old", "SKILL.md"),
    ]);
    await expect(
      readFile(join(claudeDir, "zack-old", "SKILL.md"), "utf8"),
    ).rejects.toThrow();

    // Doctor/inspect sees "modified" rather than nagging "outdated".
    const states = await inspectSkillSet(origin, ["claude-code"]);
    expect(states).toEqual([{ client: "claude-code", state: "modified" }]);

    // 4. Uninstall removes untouched managed files and keeps the user's edited file.
    const removed = await changeSkillSet("uninstall", origin, ["claude-code"]);
    expect(removed[0].state).toBe("removed");
    expect(removed[0].modified).toEqual([userEditedPath]);
    expect(await readFile(userEditedPath, "utf8")).toBe(
      "# My custom local plan\n",
    );
    await expect(
      readFile(join(claudeDir, "zack", "SKILL.md"), "utf8"),
    ).rejects.toThrow();
  });

  it("supports --only selection and --list via runSkillsCommand", async () => {
    const home = await withTempHome();
    const origin = "https://zack.example.test";
    process.env.ZACK_URL = origin;
    const bundle = makeBundle("1.0.0", {
      zack: { "SKILL.md": "# Zack\n" },
      "zack-plan": { "SKILL.md": "# Plan\n" },
      "zack-ship": { "SKILL.md": "# Ship\n" },
    });
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => Response.json(bundle)),
    );

    const out = await runSkillsCommand(
      ["install", "--client", "codex", "--only", "zack,zack-plan"],
      { json: true },
    );
    expect(out.ok).toBe(true);
    const codexDir = join(home, ".codex", "skills");
    expect(await readFile(join(codexDir, "zack", "SKILL.md"), "utf8")).toBe(
      "# Zack\n",
    );
    expect(
      await readFile(join(codexDir, "zack-plan", "SKILL.md"), "utf8"),
    ).toBe("# Plan\n");
    await expect(
      readFile(join(codexDir, "zack-ship", "SKILL.md"), "utf8"),
    ).rejects.toThrow();

    const listOut = await runSkillsCommand(["--list", "--client", "codex"], {
      json: false,
    });
    expect(listOut.ok).toBe(true);
    expect(listOut.text).toContain("zack-plan");
    expect(listOut.text).toContain("codex: current");
  });

  it("migrates a legacy single-skill .zack-skill.json install cleanly", async () => {
    const home = await withTempHome();
    const origin = "https://zack.example.test";
    const legacyFiles = { "SKILL.md": "# Old Zack\n" };
    const { createHash } = await import("node:crypto");
    const legacyHash = createHash("sha256")
      .update(JSON.stringify(legacyFiles))
      .digest("hex");
    const zackDir = join(home, ".cursor", "skills", "zack");
    await mkdir(zackDir, { recursive: true });
    await writeFile(join(zackDir, "SKILL.md"), legacyFiles["SKILL.md"]);
    await writeFile(
      join(zackDir, ".zack-skill.json"),
      JSON.stringify({ origin, version: `0.9.0.${legacyHash}` }),
    );

    const nextBundle = makeBundle("1.0.0", {
      zack: { "SKILL.md": "# New Zack\n" },
      "zack-work": { "SKILL.md": "# Work\n" },
    });
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => Response.json(nextBundle)),
    );

    const res = await changeSkillSet("update", origin, [
      "cursor" as SkillSetClient,
    ]);
    expect(res[0].state).toBe("updated");
    expect(await readFile(join(zackDir, "SKILL.md"), "utf8")).toBe(
      "# New Zack\n",
    );
    expect(
      await readFile(
        join(home, ".cursor", "skills", "zack-work", "SKILL.md"),
        "utf8",
      ),
    ).toBe("# Work\n");
    await expect(readFile(join(zackDir, ".zack-skill.json"))).rejects.toThrow();
  });
});
