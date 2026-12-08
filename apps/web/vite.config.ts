import { execFile } from "node:child_process";
import { cp, mkdir, readdir } from "node:fs/promises";
import { resolve } from "node:path";
import { promisify } from "node:util";
import tailwindcss from "@tailwindcss/vite";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import react from "@vitejs/plugin-react";
import { nitro } from "nitro/vite";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [
    {
      name: "zack-code-worker",
      resolveId: (id) =>
        id === "virtual:zack-code-worker" ? `\0${id}` : undefined,
      async load(id) {
        if (id !== "\0virtual:zack-code-worker") return;
        const entry = resolve(
          import.meta.dirname,
          "../../packages/core/src/code/worker.ts",
        );
        this.addWatchFile(entry);
        const { stdout } = await promisify(execFile)(
          "bun",
          ["build", entry, "--target=node", "--format=cjs", "--minify"],
          { maxBuffer: 8 * 1024 * 1024 },
        );
        return `export default ${JSON.stringify(stdout)};`;
      },
    },
    nitro({
      plugins: [resolve(import.meta.dirname, "src/server/startup.server.ts")],
      // Mails load their chrome and fonts from here, from any mail client.
      routeRules: {
        "/mail/**": {
          headers: {
            "access-control-allow-origin": "*",
            "cache-control": "public, max-age=86400",
          },
        },
      },
      hooks: {
        compiled: async ({ options }) => {
          const docs = resolve(options.output.serverDir, "docs");
          await mkdir(docs, { recursive: true });
          const sourceDocs = resolve(import.meta.dirname, "../../docs");
          const guides = (await readdir(sourceDocs)).filter((file) =>
            /^[a-z][a-z0-9-]*\.md$/.test(file),
          );
          await Promise.all([
            ...[...guides, "integrations", "agents/skill"].map((file) =>
              cp(resolve(sourceDocs, file), resolve(docs, file), {
                recursive: true,
              }),
            ),
            cp(
              resolve(
                import.meta.dirname,
                "../../packages/core/src/db/migrations",
              ),
              resolve(options.output.serverDir, "migrations"),
              { recursive: true },
            ),
          ]);
        },
      },
    }),
    tanstackStart(),
    react(),
    tailwindcss(),
  ],
  server: { port: 4310, strictPort: true },
});
