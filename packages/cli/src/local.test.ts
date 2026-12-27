import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, it, vi } from "vitest";
import { update } from "./local.ts";

it("prints the advertised npm command without replacing npm's installed bundle", async () => {
  const temp = await mkdtemp(join(tmpdir(), "zack-npm-update-"));
  const packageDir = join(temp, "node_modules", "@farnquadrat", "zack");
  const executable = join(packageDir, "zack.mjs");
  const version = "1.0.0+git.abcdef00abcd";
  const origin = "https://zack.farnquadrat.example";
  const previous = process.argv[1];
  try {
    await mkdir(packageDir, { recursive: true });
    await writeFile(
      join(packageDir, "package.json"),
      JSON.stringify({
        name: "@farnquadrat/zack",
        bin: { zack: "./zack.mjs" },
      }),
    );
    await writeFile(executable, "npm's current bytes");
    process.argv[1] = executable;
    const fetch = vi.fn(async () =>
      Response.json({
        version,
        sha256: "a".repeat(64),
        bundle: `/cli/zack-${version}.mjs`,
        tarball: `/cli/zack-${version}.tgz`,
      }),
    );
    vi.stubGlobal("fetch", fetch);
    expect(await update(origin)).toEqual({
      version,
      updated: false,
      command: `npm install -g '${origin}/cli/zack-${version}.tgz'`,
    });
    // zack connect asks like this: its output tells agents to run what it prints.
    const declined = await update(origin, undefined, false, async () => false);
    expect(declined.command).toBeUndefined();
    expect(declined.note).toContain(version);
    expect(declined.note).toContain("A person can run `zack update`");
    expect(declined.note).not.toContain("npm");
    await writeFile(
      join(packageDir, "package.json"),
      JSON.stringify({
        name: "@farnquadrat/zack",
        bin: { zack: "./other.mjs" },
      }),
    );
    expect((await update(origin)).command).toBeUndefined();
    expect(fetch).toHaveBeenCalledTimes(3);
    expect(await readFile(executable, "utf8")).toBe("npm's current bytes");
  } finally {
    process.argv[1] = previous;
    vi.unstubAllGlobals();
    await rm(temp, { recursive: true, force: true });
  }
});

it("opens a project key through its visible task, never its suffix", async () => {
  const { taskUrl } = await import("./local.ts");
  const client = await import("./client.ts");
  const origin = "https://board.example.test";
  const credentials = { url: origin, token: "example" };
  vi.spyOn(client, "getCredentials").mockResolvedValue(credentials);
  const call = vi.spyOn(client, "invoke").mockResolvedValue({ num: 99 });
  try {
    expect(await taskUrl(origin, "HOME-12")).toBe(`${origin}/?t=99`);
    expect(call).toHaveBeenCalledWith(credentials, "task.get", {
      id: "HOME-12",
    });
    expect(await taskUrl(origin, "Z-12")).toBe(`${origin}/?t=12`);
    expect(call).toHaveBeenCalledTimes(1);
    call.mockRejectedValue(new Error("Task not found"));
    await expect(taskUrl(origin, "HIDDEN-12")).rejects.toThrow(
      "Task not found",
    );
  } finally {
    vi.restoreAllMocks();
  }
});
