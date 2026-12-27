import { mkdtemp, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, it } from "vitest";
import { codexChoices } from "./line-model.ts";

it.skipIf(process.platform === "win32")(
  "starts without a picker if the catalog ignores termination",
  async () => {
    const folder = await mkdtemp(join(tmpdir(), "line-model-"));
    const program = join(folder, "catalog");
    await writeFile(program, "#!/bin/sh\ntrap '' TERM\nexec sleep 12\n", {
      mode: 0o755,
    });
    expect(await codexChoices(program, folder, {})).toEqual({
      models: [],
      efforts: [],
    });
  },
  9_000,
);
