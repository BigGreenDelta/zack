import { afterEach, describe, expect, it, vi } from "vitest";
import {
  desktopInstaller,
  desktopRelease,
  windowsInstaller,
} from "./desktop-downloads.server";

const mac = {
  file: "Zack-0.1.0-macos-universal.zip",
  size: 404,
  sha256: "ab".repeat(32),
  signature: "cd".repeat(64),
};
const manifest = {
  version: "0.1.0",
  date: "2026-12-08T10:00:00Z",
  platforms: { "macos-universal": mac },
};

afterEach(() => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});

describe("desktop downloads", () => {
  it("shows unpublished when the bucket is missing", async () => {
    vi.stubEnv("ZACK_DOWNLOADS_URL", "");
    expect(await desktopRelease()).toBeNull();
    expect((await desktopInstaller()).status).toBe(404);
    expect((await windowsInstaller()).status).toBe(404);
  });

  it("resolves release files under the configured prefix and serves a verified installer", async () => {
    vi.stubEnv("ZACK_DOWNLOADS_URL", "https://downloads.example/releases");
    const fetchManifest = vi.fn(async () => Response.json(manifest));
    vi.stubGlobal("fetch", fetchManifest);
    const release = await desktopRelease();
    expect(release?.platforms["windows-x64"]).toBeUndefined();
    expect(fetchManifest.mock.calls).toHaveLength(4);
    expect(fetchManifest).toHaveBeenCalledWith(
      new URL("https://downloads.example/releases/latest.json"),
      expect.objectContaining({ redirect: "error" }),
    );
    const installer = await desktopInstaller();
    expect(installer.status).toBe(200);
    const script = await installer.text();
    expect(script).toContain(
      `'https://downloads.example/releases/${mac.file}'`,
    );
    expect(script).toContain(`'${mac.sha256}' | /usr/bin/shasum`);
  });

  it("uses each platform's newest archive and reports its own build metadata", async () => {
    vi.stubEnv("ZACK_DOWNLOADS_URL", "https://downloads.example/releases");
    const linux = { ...mac, file: "Zack-0.5.0-linux-x64.tar.gz" };
    const current = {
      version: "0.1.42",
      productVersion: "0.5.0",
      date: "2026-12-10T00:00:00Z",
      platforms: { "linux-x64": linux },
    };
    vi.stubGlobal("fetch", async (url: URL) => {
      if (url.pathname.endsWith("/latest-linux-x64.json"))
        return Response.json(current);
      if (url.pathname.endsWith("/latest.json")) return Response.json(manifest);
      return new Response(null, { status: 404 });
    });
    const release = await desktopRelease();
    expect(release?.platforms["macos-universal"]?.version).toBe(
      manifest.version,
    );
    expect(release?.platforms["linux-x64"]).toMatchObject({
      url: `https://downloads.example/releases/${linux.file}`,
      version: current.productVersion,
      date: current.date,
    });
  });

  it("uses the Windows archive and verifies it before installing Zack.exe", async () => {
    vi.stubEnv("ZACK_DOWNLOADS_URL", "https://downloads.example/releases");
    const windows = { ...mac, file: "Zack-0.1.0-windows-x64.zip" };
    vi.stubGlobal("fetch", async () =>
      Response.json({
        ...manifest,
        platforms: { "windows-x64": windows },
      }),
    );
    expect((await desktopInstaller()).status).toBe(404);
    const installer = await windowsInstaller();
    expect(installer.status).toBe(200);
    const script = await installer.text();
    expect(script).toContain(
      `'https://downloads.example/releases/${windows.file}'`,
    );
    expect(script).toContain(`-ne '${windows.sha256}'`);
    expect(script.indexOf("Get-FileHash")).toBeLessThan(
      script.indexOf("Expand-Archive"),
    );
  });

  it.each(["../Zack.zip", "https://other.example/Zack.zip", "Zack';foo.zip"])(
    "rejects a manifest file outside the release filename format (%s)",
    async (file) => {
      vi.stubEnv("ZACK_DOWNLOADS_URL", "https://downloads.example");
      vi.stubGlobal("fetch", async () =>
        Response.json({
          ...manifest,
          platforms: { "macos-universal": { ...mac, file } },
        }),
      );
      expect(await desktopRelease()).toBeNull();
      expect((await desktopInstaller()).status).toBe(404);
    },
  );
});
