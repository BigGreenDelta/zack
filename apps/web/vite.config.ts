import { cp, mkdir, readdir } from "node:fs/promises";
import { resolve } from "node:path";
import tailwindcss from "@tailwindcss/vite";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import react from "@vitejs/plugin-react";
import { nitro } from "nitro/vite";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [
    nitro({
      plugins: [resolve(import.meta.dirname, "src/server/startup.server.ts")],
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
