import { mkdtemp, open, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { maxFileSize } from "@zack/core/file-limit";
import { afterEach, expect, it, vi } from "vitest";
import { upload } from "./local.ts";

afterEach(() => vi.unstubAllGlobals());

it("uploads a file of exactly 50 MB and refuses one byte more", async () => {
  const folder = await mkdtemp(join(tmpdir(), "zack-file-limit-"));
  const sizes: number[] = [];
  const timeout = vi.spyOn(AbortSignal, "timeout");
  vi.stubGlobal("fetch", async (_url: string, init: RequestInit) => {
    const file = (init.body as FormData).get("file");
    sizes.push((file as File).size);
    return Response.json({ ok: true, data: { id: "f1" } });
  });
  const path = join(folder, "plan.pdf");
  const send = async (size: number) => {
    const file = await open(path, "w");
    await file.truncate(size);
    await file.close();
    return upload({ url: "https://zack.example.test", token: "zk_test" }, path);
  };
  try {
    expect((await send(maxFileSize)).id).toBe("f1");
    // 15 seconds, the limit of other calls, are too short for this.
    expect(timeout).toHaveBeenCalledWith(5 * 60_000);
    await expect(send(maxFileSize + 1)).rejects.toThrow(
      "Files must be 50 MB or smaller.",
    );
    expect(sizes).toEqual([50 * 1024 * 1024]);
  } finally {
    timeout.mockRestore();
    await rm(folder, { recursive: true, force: true });
  }
});
