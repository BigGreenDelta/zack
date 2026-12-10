import { afterEach, describe, expect, it, vi } from "vitest";
import { desktopDownloadLabel } from "../lib/desktop-release";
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
    expect(fetchManifest.mock.calls).toHaveLength(1);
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

  it("shows the product version separately from the updater version", async () => {
    vi.stubEnv("ZACK_DOWNLOADS_URL", "https://downloads.example/releases");
    vi.stubGlobal("fetch", async () =>
      Response.json({
        ...manifest,
        version: "0.1.42",
        productVersion: "0.5.0",
      }),
    );
    expect(
      (await desktopRelease())?.platforms["macos-universal"]?.version,
    ).toBe("0.5.0");
  });

  it("keeps the previous Mac download and only advertises builds published for a platform", async () => {
    vi.stubEnv("ZACK_DOWNLOADS_URL", "https://downloads.example/releases");
    const linux = {
      ...mac,
      file: "Zack-0.1.42-linux-x64.tar.gz",
      version: "0.1.42",
      productVersion: "0.5.0",
      date: "2026-12-09T10:00:00Z",
    };
    const windows = { ...linux, file: "Zack-0.1.42-windows-x64.zip" };
    const before = {
      platforms: {
        "macos-universal": {
          ...mac,
          version: manifest.version,
          date: manifest.date,
        },
        "linux-x64": linux,
        "windows-x64": windows,
      },
    };
    const fetchManifest = vi.fn(async () => Response.json(before));
    vi.stubGlobal("fetch", fetchManifest);

    const linuxBuild = (await desktopRelease())?.platforms["linux-x64"];
    expect(linuxBuild).toMatchObject({
      version: "0.5.0",
      date: linux.date,
      url: `https://downloads.example/releases/${linux.file}`,
    });
    expect(desktopDownloadLabel(linuxBuild?.version, "de")).toBe(
      "Desktop-App herunterladen · 0.5.0",
    );
    const macBuild = (await desktopRelease())?.platforms["macos-universal"];
    expect(desktopDownloadLabel(macBuild?.version, "de")).toBe(
      "Desktop-App herunterladen · 0.1.0",
    );
    expect(desktopDownloadLabel(macBuild?.version, "en")).toBe(
      "Get the desktop app · 0.1.0",
    );
    expect(await (await desktopInstaller()).text()).toContain(
      "This installer is for macOS.",
    );
    expect(
      await (
        await desktopInstaller(
          new Request("https://zack.example/install-app.sh?lang=de"),
        )
      ).text(),
    ).toContain("Dieser Installer ist für macOS.");
    expect(await (await desktopInstaller()).text()).toContain(mac.file);

    const nextMac = {
      ...linux,
      file: "Zack-0.1.43-macos-universal.zip",
      version: "0.1.43",
    };
    fetchManifest.mockImplementation(async () =>
      Response.json({
        platforms: { ...before.platforms, "macos-universal": nextMac },
      }),
    );
    expect(
      (await desktopRelease())?.platforms["macos-universal"]?.version,
    ).toBe("0.5.0");
    expect(await (await desktopInstaller()).text()).toContain(nextMac.file);
    expect((await desktopRelease())?.platforms["linux-x64"]).toEqual(
      linuxBuild,
    );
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
