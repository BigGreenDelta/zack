import {
  mkdir,
  mkdtemp,
  readFile,
  rm,
  stat,
  writeFile,
} from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { skillSetDigest } from "@zack/core";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Harness } from "./hook-events.ts";

vi.setConfig({ testTimeout: 60_000 });
const identity = { url: "https://team.example.test", handle: "takt" };
const credentials = { url: identity.url, token: "fixture-token" };
let home: string;
let skills: Record<string, Record<string, string>>;
let status = 200;

beforeEach(async () => {
  home = await mkdtemp(join(tmpdir(), "zack-connect-team-"));
  for (const name of ["HOME", "USERPROFILE", "ZACK_TEST_HOME"])
    vi.stubEnv(name, home);
  expect(homedir()).toBe(home);
  vi.stubEnv("XDG_CONFIG_HOME", join(home, ".config"));
  for (const name of [
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
    "GEMINI_CLI_HOME",
    "ZACK_PROFILE",
    "ZACK_TOKEN_FILE",
  ])
    vi.stubEnv(name, undefined);
  vi.stubEnv("ZACK_URL", credentials.url);
  vi.stubEnv("ZACK_TOKEN", credentials.token);
  vi.stubEnv("PATH", "");
  vi.resetModules();
  status = 200;
  skills = { billing: { "SKILL.md": "Send invoices on Friday\n" } };
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string) => {
      if (status !== 200) return new Response(null, { status });
      const [slug, ...file] = new URL(url).pathname
        .replace("/skills/team/", "")
        .split("/");
      if (slug !== "manifest.json")
        return new Response(skills[slug][file.join("/")]);
      return Response.json({
        version: "a".repeat(64),
        skills: Object.entries(skills).map(([slug, files]) => ({
          slug,
          title: slug,
          description: slug,
          files: Object.keys(files),
          hash: skillSetDigest({ [slug]: { files } }),
        })),
      });
    }),
  );
}, 30_000);
afterEach(async () => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
  await rm(home, { recursive: true, force: true });
});

const read = (path: string) =>
  readFile(join(home, path), "utf8").catch(() => null);
async function setup(harnesses: Harness[]) {
  const { installConnection, removeConnection } = await import(
    "./connect-install.ts"
  );
  const { connectTeamSkills } = await import("./connect-team.ts");
  await installConnection(identity, harnesses);
  return {
    team: () => connectTeamSkills(credentials, harnesses),
    remove: removeConnection,
  };
}
const claude = ".claude/skills/zack-team/billing/SKILL.md";

it("installs the playbooks for the harnesses it set up and removes them again", async () => {
  const { team, remove } = await setup(["claude-code", "antigravity"]);
  const changes = await team();
  expect(changes).toHaveLength(2);
  expect(changes[0]).toContain("claude-code team skills · installed · billing");
  expect(changes[1]).toContain("antigravity team skills · installed · billing");
  expect(await read(claude)).toBe("Send invoices on Friday\n");
  expect((await team())[0]).toContain("current");
  skills.billing["SKILL.md"] = "Send invoices on Monday\n";
  expect((await team())[0]).toContain("updated");
  expect(await read(claude)).toBe("Send invoices on Monday\n");
  expect(await remove()).toContain(`Removed skill file ${join(home, claude)}.`);
  await expect(stat(join(home, ".claude/skills/zack-team"))).rejects.toThrow();
  expect(await read(".config/zack/team-skills.json")).toBeNull();
});

it("says and does nothing without playbooks, and clears those that are gone", async () => {
  const { team } = await setup(["claude-code"]);
  const saved = skills;
  skills = {};
  expect(await team()).toEqual([]);
  await expect(stat(join(home, ".claude/skills/zack-team"))).rejects.toThrow();
  skills = saved;
  await team();
  skills = {};
  expect(await team()).toEqual([`Removed skill file ${join(home, claude)}.`]);
  expect(await team()).toEqual([]);
});

it("keeps files a person wrote or changed, also when it is removed", async () => {
  const { team, remove } = await setup(["claude-code"]);
  await mkdir(dirname(join(home, claude)), { recursive: true });
  await writeFile(join(home, claude), "My own file");
  skills.travel = { "SKILL.md": "Book trains\n" };
  const travel = ".claude/skills/zack-team/travel/SKILL.md";
  expect(await team()).toContain(
    `Kept changed skill file ${join(home, claude)}.`,
  );
  await writeFile(join(home, travel), "My edits");
  skills.travel["SKILL.md"] = "Book flights\n";
  await team();
  await remove();
  expect(await read(claude)).toBe("My own file");
  expect(await read(travel)).toBe("My edits");
});

it("leaves the team skills a person installed on their own when it is removed", async () => {
  const { runSkillsCommand } = await import("./skills-command.ts");
  await runSkillsCommand(["install", "--team", "--client", "claude-code"], {
    json: true,
  });
  const { team, remove } = await setup(["claude-code"]);
  await team();
  await remove();
  expect(await read(claude)).toBe("Send invoices on Friday\n");
});

it("reports a failure in one line and never throws", async () => {
  const { team } = await setup(["claude-code"]);
  status = 500;
  const [line, ...rest] = await team();
  expect(line).toContain("Team skills · not installed");
  expect(rest).toEqual([]);
  const { connectTeamSkills } = await import("./connect-team.ts");
  status = 200;
  vi.stubGlobal("fetch", (_url: string, init: RequestInit) => {
    init.signal?.throwIfAborted();
    return new Promise((_, reject) =>
      init.signal?.addEventListener("abort", () => reject(new Error("late"))),
    );
  });
  expect(
    await connectTeamSkills(credentials, ["claude-code"], Date.now() + 3_050),
  ).toHaveLength(1);
});

it("tells a new session when the installed team skills are old, not when a person edited them", async () => {
  const { team } = await setup(["claude-code"]);
  const { teamSkillsNotice } = await import("./team-notice.ts");
  const notice = () => teamSkillsNotice(AbortSignal.timeout(3_000));
  expect(await notice()).toBeUndefined();
  expect(fetch).not.toHaveBeenCalled();
  await team();
  await writeFile(join(home, claude), "My edits");
  expect(await notice()).toBeUndefined();
  skills.billing["SKILL.md"] = "Send invoices on Monday\n";
  expect(await notice()).toContain("`zack skills install --team`");
  await team();
  expect(await notice()).toBeUndefined();
});
