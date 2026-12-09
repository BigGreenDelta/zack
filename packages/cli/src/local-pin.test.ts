import { mkdir, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { afterAll, expect, it, vi } from "vitest";

// The config directory is read when the client module loads.
const home = vi.hoisted(() => {
  const path = `${process.env.TMPDIR ?? "/tmp"}/zack-pin-${process.pid}`;
  process.env.XDG_CONFIG_HOME = path;
  return path;
});
const { pinPath, update } = await import("./local.ts");

afterAll(async () => {
  await rm(home, { recursive: true, force: true });
});

it("takes no code from a server other than the one it was installed from", async () => {
  // Never the real config of the machine running the test.
  expect(pinPath().startsWith(home)).toBe(true);
  await mkdir(join(home, "zack"), { recursive: true });
  await writeFile(pinPath(), "https://installed.example.test\n");
  const fetch = vi.fn();
  vi.stubGlobal("fetch", fetch);
  try {
    const result = await update("https://other.example.test");
    expect(result.updated).toBe(false);
    expect(result.note).toContain("https://installed.example.test");
    expect(result.note).toContain("to switch on purpose");
    expect(fetch).not.toHaveBeenCalled();
  } finally {
    vi.unstubAllGlobals();
  }
});

it("does not replace itself when it does not know where it was installed from", async () => {
  await rm(pinPath(), { force: true });
  const version = "9.9.9+git.abcdef0";
  const fetch = vi.fn(
    async () =>
      new Response(
        JSON.stringify({
          version,
          sha256: "a".repeat(64),
          bundle: `/cli/zack-${version}.mjs`,
          tarball: `/cli/zack-${version}.tgz`,
        }),
      ),
  );
  vi.stubGlobal("fetch", fetch);
  try {
    const result = await update("https://prompt.example.test");
    expect(result.updated).toBe(false);
    expect(result.note).toContain("does not know which server");
    expect(result.note).toContain("to switch on purpose");
    // It read the release list, and fetched no code.
    expect(fetch).toHaveBeenCalledTimes(1);
  } finally {
    vi.unstubAllGlobals();
  }
});
