import {
  mkdir,
  mkdtemp,
  readFile,
  rename,
  rm,
  stat,
  symlink,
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
  expect(await notice()).toContain(
    "`zack skills install --team --client claude-code`",
  );
  await team();
  expect(await notice()).toBeUndefined();
});

it("leaves out playbooks with the name of a built-in skill, and says so", async () => {
  const { team } = await setup(["claude-code"]);
  const { billing } = skills;
  skills = { zack: billing, "zack-plan": billing };
  const line =
    "Team skills left out, Zack has its own with this name: zack, zack-plan.";
  expect(await team()).toEqual([line]);
  skills.billing = billing;
  const changes = await team();
  expect(changes).toContain(line);
  expect(changes.join("\n")).toContain("installed · billing ·");
  await expect(
    stat(join(home, ".claude/skills/zack-team/zack")),
  ).rejects.toThrow();
  const { runSkillsCommand } = await import("./skills-command.ts");
  const manual = ["install", "--team", "--client", "claude-code"];
  expect((await runSkillsCommand(manual, { json: false })).text).toContain(
    line,
  );
});

it("names a person's own skill with the name of a team skill", async () => {
  const { team } = await setup(["claude-code", "codex"]);
  skills["3d-print"] = { "SKILL.md": "Level the bed\n" };
  const own = [
    ".claude/skills/billing/SKILL.md",
    ".agents/skills/3d-print/SKILL.md",
  ].map((path) => join(home, path));
  for (const path of own) {
    await mkdir(dirname(path), { recursive: true });
    await writeFile(path, "Mine");
  }
  const lines = (await team()).filter((line) => line.includes("same name"));
  expect(lines).toHaveLength(2);
  expect(lines[0]).toContain(`${own[0]} has the same name`);
  expect(lines[1]).toContain(`${own[1]} has the same name`);
  expect(await readFile(own[0], "utf8")).toBe("Mine");
});

it("removes the team skills of a program that is gone", async () => {
  const { team } = await setup(["claude-code", "antigravity"]);
  await team();
  const { connectTeamSkills } = await import("./connect-team.ts");
  const changes = await connectTeamSkills(credentials, ["antigravity"]);
  expect(changes[0]).toBe(`Removed skill file ${join(home, claude)}.`);
  expect(changes[1]).toContain("antigravity team skills · current");
  expect(await read(claude)).toBeNull();
});

it("does not call the skills current when a folder is refused", async () => {
  const { team } = await setup(["claude-code", "antigravity"]);
  await mkdir(join(home, ".claude/skills"), { recursive: true });
  await symlink(home, join(home, ".claude/skills/zack-team"));
  const changes = await team();
  expect(changes[0]).toContain("Refusing symlinked");
  expect(changes[1]).toContain("installed");
  const receipt = await read(".config/zack/team-skills.json");
  expect(Object.keys(JSON.parse(receipt ?? "").folders)).toEqual([
    join(home, ".gemini/config/skills/zack-team"),
  ]);
});

it("lists the team skills of another workspace that it replaces", async () => {
  const { team } = await setup(["claude-code"]);
  await team();
  skills = { travel: { "SKILL.md": "Book trains\n" } };
  const { connectTeamSkills } = await import("./connect-team.ts");
  const other = { ...credentials, url: "https://other.example.test" };
  expect(await connectTeamSkills(other, ["claude-code"])).toContain(
    `Replaced the team skills of ${credentials.url} in ${join(home, ".claude/skills/zack-team")}: billing.`,
  );
  expect(await connectTeamSkills(other, ["claude-code"])).toHaveLength(1);
});

it("still owns the team skills of a program whose folder was away for a while", async () => {
  const { team, remove } = await setup(["claude-code", "antigravity"]);
  await team();
  const { connectTeamSkills } = await import("./connect-team.ts");
  await rename(join(home, ".claude"), join(home, "away"));
  await connectTeamSkills(credentials, ["antigravity"]);
  await rename(join(home, "away"), join(home, ".claude"));
  expect(await remove()).toContain(`Removed skill file ${join(home, claude)}.`);
  expect(await read(claude)).toBeNull();
  expect(await read(".config/zack/team-skills.json")).toBeNull();
});

it("does not remove team skills through a link", async () => {
  const { team, remove } = await setup(["claude-code", "antigravity"]);
  await team();
  const root = join(home, ".claude/skills/zack-team");
  await rename(root, join(home, "moved"));
  await symlink(join(home, "moved"), root);
  const { connectTeamSkills } = await import("./connect-team.ts");
  const line = `claude-code team skills · Refusing symlinked team skill path ${root}.`;
  const changes = await connectTeamSkills(credentials, ["antigravity"]);
  expect(changes.filter((change) => change === line)).toHaveLength(1);
  expect((await remove()).filter((change) => change === line)).toHaveLength(1);
  expect(await read("moved/billing/SKILL.md")).toBe(
    "Send invoices on Friday\n",
  );
});

it("counts the other programs before it calls the computer current or empty", async () => {
  const { runSkillsCommand } = await import("./skills-command.ts");
  const { teamSkillsNotice } = await import("./team-notice.ts");
  const run = async (action: string, client: string) =>
    (
      await runSkillsCommand([action, "--team", "--client", client], {
        json: false,
      })
    ).text;
  const notice = () => teamSkillsNotice(AbortSignal.timeout(3_000));
  const receipt = () => read(".config/zack/team-skills.json");
  await run("install", "claude-code");
  await run("install", "codex");
  skills.billing["SKILL.md"] = "Send invoices on Monday\n";
  const codex = join(home, ".codex/skills/zack-team");
  expect(await run("install", "claude-code")).toContain(
    `The team skills in ${codex} have another version. Update them with \`zack skills install --team --client codex\`.`,
  );
  expect(await notice()).toContain("out of date");
  expect(await run("install", "codex")).not.toContain("another version");
  expect(await notice()).toBeUndefined();
  await run("uninstall", "claude-code");
  expect(await receipt()).not.toBeNull();
  skills.billing["SKILL.md"] = "Send invoices on Tuesday\n";
  expect(await notice()).toContain("out of date");
  await run("uninstall", "codex");
  expect(await receipt()).toBeNull();
});

it("counts the folder of a program only connect knows", async () => {
  const { team, remove } = await setup(["antigravity"]);
  await team();
  const { runSkillsCommand } = await import("./skills-command.ts");
  const manual = ["install", "--team", "--client", "claude-code"];
  skills.billing["SKILL.md"] = "Send invoices on Monday\n";
  const { text } = await runSkillsCommand(manual, { json: false });
  expect(text).toContain("another version. Update them with `zack connect`.");
  await remove();
  expect(await read(".config/zack/team-skills.json")).not.toBeNull();
});

const teamCommand = async (command: string) => {
  const { runSkillsCommand } = await import("./skills-command.ts");
  return (await runSkillsCommand(command.split(" "), { json: false })).text;
};
const sessionNotice = async () => {
  const { teamSkillsNotice } = await import("./team-notice.ts");
  return teamSkillsNotice(AbortSignal.timeout(3_000));
};
/** Does what the notice says, as a shell without variables of its own would. */
async function follow(notice: string | undefined) {
  const [, variable, value, rest] =
    /`(?:(\w+)='([^']*)' )?zack skills ([^`]+)`/.exec(notice ?? "") ?? [];
  expect(rest).toBeDefined();
  const names = ["CLAUDE_CONFIG_DIR", "CODEX_HOME", "GEMINI_CLI_HOME"];
  const before = names.map((name) => process.env[name]);
  for (const name of names)
    vi.stubEnv(name, name === variable ? value : undefined);
  await teamCommand(rest);
  names.forEach((name, i) => {
    vi.stubEnv(name, before[i]);
  });
}

it.each([
  ["claude-code", "CLAUDE_CONFIG_DIR", "old home", "new home"],
  ["claude-code", "CLAUDE_CONFIG_DIR", undefined, "new home"],
  ["claude-code", "CLAUDE_CONFIG_DIR", "old home", undefined],
  ["claude-code", "CLAUDE_CONFIG_DIR", "same home", "same home"],
  ["codex", "CODEX_HOME", "old home", "new home"],
  ["codex", "CODEX_HOME", "old home", undefined],
  ["gemini", "GEMINI_CLI_HOME", "old home", "new home"],
] as const)(
  "names a command that clears the notice: %s, %s from %s to %s",
  async (harness, variable, from, to) => {
    const set = (name?: string) =>
      vi.stubEnv(variable, name && join(home, name));
    set(from);
    const { team } = await setup([harness]);
    await team();
    set(to);
    skills.billing["SKILL.md"] = "Send invoices on Monday\n";
    const notice = await sessionNotice();
    expect(notice).toContain(`for ${harness} are out of date`);
    await follow(notice);
    expect(await sessionNotice()).toBeUndefined();
    // The folder in use now has its own version, and its own notice.
    await team();
    skills.billing["SKILL.md"] = "Send invoices on Tuesday\n";
    await team();
    for (let left = await sessionNotice(); left; left = await sessionNotice()) {
      await follow(left);
      expect(await sessionNotice()).not.toBe(left);
    }
  },
);

it("clears the notice for the old folder of Codex, also when connect uses another", async () => {
  await teamCommand("install --team --client codex");
  await mkdir(join(home, ".agents/skills/zack"), { recursive: true });
  skills.billing["SKILL.md"] = "Send invoices on Monday\n";
  const notice = await sessionNotice();
  expect(notice).toContain(`CODEX_HOME='${join(home, ".codex")}' zack`);
  await follow(notice);
  expect(await sessionNotice()).toBeUndefined();
});

it("tells of the workspace and the program that are out of date when two have their own", async () => {
  const other = "https://other.example.test";
  await teamCommand("install --team --client gemini");
  vi.stubEnv("ZACK_URL", other);
  vi.stubEnv("ZACK_PROFILE", "second");
  expect(await teamCommand("install --team --client claude-code")).toContain(
    `are from ${credentials.url}.`,
  );
  expect(await sessionNotice()).toBeUndefined();
  skills.billing["SKILL.md"] = "Send invoices on Monday\n";
  expect(await sessionNotice()).toBe(
    `The team skills of ${other} for claude-code are out of date. Update them with \`zack --profile second skills install --team --client claude-code\`.`,
  );
  await teamCommand("install --team --client claude-code");
  expect(await sessionNotice()).toBeUndefined();
  vi.stubEnv("ZACK_URL", credentials.url);
  vi.stubEnv("ZACK_PROFILE", undefined);
  const notice = await sessionNotice();
  expect(notice).toBe(
    `The team skills of ${credentials.url} for gemini are out of date. Update them with \`zack skills install --team --client gemini\`.`,
  );
  await follow(notice);
  expect(await sessionNotice()).toBeUndefined();
});

it("names one command for each way to update, and reads the receipt of an earlier version", async () => {
  const { team } = await setup(["claude-code", "codex", "antigravity"]);
  await team();
  const file = join(home, ".config/zack/team-skills.json");
  const [record] = Object.values<{ url: string; skills: string }>(
    JSON.parse(await readFile(file, "utf8")).folders ?? {},
  );
  if (record)
    await writeFile(
      file,
      JSON.stringify({ url: record.url, skills: record.skills }),
    );
  expect(await sessionNotice()).toBeUndefined();
  skills.billing["SKILL.md"] = "Send invoices on Monday\n";
  expect(await sessionNotice()).toBe(
    `The team skills of ${credentials.url} for claude-code, codex, antigravity are out of date. Update them with \`zack skills install --team --client claude-code --client codex\` and \`zack connect\`.`,
  );
  await teamCommand("install --team --client codex");
  expect(await sessionNotice()).toContain("for claude-code, antigravity are");
  await team();
  expect(await sessionNotice()).toBeUndefined();
});

it("keeps the entry of every folder when several installs run at once", async () => {
  const clients = ["claude-code", "codex", "cursor", "gemini"] as const;
  await teamCommand(
    `install --team ${clients.map((c) => `--client ${c}`).join(" ")}`,
  );
  const file = join(home, ".config/zack/team-skills.json");
  const all = JSON.parse(await readFile(file, "utf8")).folders;
  expect(Object.keys(all)).toHaveLength(clients.length);
  await rm(file);
  const { noteTeamSkills } = await import("./team-notice.ts");
  const { teamManifest } = await import("./skills-command.ts");
  const source = await teamManifest(credentials);
  await Promise.all(
    Object.entries<{ client: (typeof clients)[number] }>(all).map(
      ([path, { client }]) =>
        noteTeamSkills(source, [{ client, path, state: "current" }]),
    ),
  );
  expect(JSON.parse(await readFile(file, "utf8")).folders).toEqual(all);
});
