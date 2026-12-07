import { chmod, mkdir, writeFile } from "node:fs/promises";
import { manifest } from "@zack/core";

const dist = new URL("./dist/", import.meta.url);
await mkdir(dist, { recursive: true });
const built = await Bun.build({
  entrypoints: [new URL("./src/main.ts", import.meta.url).pathname],
  target: "node",
  outdir: dist.pathname,
  external: ["@modelcontextprotocol/server", "fflate"],
});
if (!built.success)
  throw new AggregateError(built.logs, "The Zack CLI build failed.");
await chmod(new URL("main.js", dist), 0o755);
await writeFile(new URL("ops.json", dist), JSON.stringify(manifest));
