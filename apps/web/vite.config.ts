import { cp, mkdir } from "node:fs/promises";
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
          await mkdir(resolve(docs, "integrations"), { recursive: true });
          await Promise.all([
            ...[
              "setup.md",
              "time.md",
              "ideen.md",
              "asse.md",
              "integrations/slack.md",
              "integrations/extraction.md",
            ].map((file) =>
              cp(
                resolve(import.meta.dirname, "../../docs", file),
                resolve(docs, file),
              ),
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
