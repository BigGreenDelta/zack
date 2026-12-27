import { execFile, execFileSync } from "node:child_process";
import { cp, mkdir, readdir } from "node:fs/promises";
import { resolve } from "node:path";
import { promisify } from "node:util";
import tailwindcss from "@tailwindcss/vite";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import react from "@vitejs/plugin-react";
import { nitro } from "nitro/vite";
import { defineConfig } from "vite";

// The commit this build was made from, shown next to the version. The image
// build passes it in; a local build asks git.
function buildCommit() {
  const given = process.env.ZACK_GIT_SHA || process.env.RAILWAY_GIT_COMMIT_SHA;
  if (given) return given;
  try {
    return execFileSync("git", ["rev-parse", "HEAD"], {
      cwd: import.meta.dirname,
      encoding: "utf8",
    }).trim();
  } catch {
    return "";
  }
}

/** The browser build's file for each language, read by the server build after it. */
const languageChunks: Record<string, string> = {};

export default defineConfig({
  define: { __ZACK_COMMIT__: JSON.stringify(buildCommit()) },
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
    {
      name: "zack-language-chunks",
      apply: "build",
      transform(code, id) {
        if (
          this.environment.name === "client" ||
          !id.endsWith("i18n/request.ts")
        )
          return;
        return code.replaceAll(
          "__ZACK_LANGUAGE_CHUNKS__",
          JSON.stringify(languageChunks),
        );
      },
      generateBundle(_options, bundle) {
        if (this.environment.name !== "client") return;
        for (const chunk of Object.values(bundle)) {
          const language =
            chunk.type === "chunk" &&
            /i18n\/src\/generated\/(en|de|ru)\.ts$/.exec(
              chunk.facadeModuleId ?? "",
            );
          if (language) languageChunks[language[1]] = `/${chunk.fileName}`;
        }
      },
    },
    nitro({
      plugins: [resolve(import.meta.dirname, "src/server/startup.server.ts")],
      // The host in front of Zack sends what it gets: files are compressed at
      // build time, pages and operations as they leave.
      compressPublicAssets: { brotli: true, gzip: true },
      handlers: [
        {
          route: "/**",
          middleware: true,
          handler: resolve(
            import.meta.dirname,
            "src/server/compress.server.ts",
          ),
        },
      ],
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
            ...[
              ...guides,
              "integrations",
              "agents",
              "setup",
              "slack-manifest.yaml",
            ].map((file) =>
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
            cp(
              resolve(
                import.meta.dirname,
                "../../packages/core/src/db/migrations-ours",
              ),
              resolve(options.output.serverDir, "migrations-ours"),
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
  environments: {
    client: {
      build: {
        rolldownOptions: {
          output: {
            // What most pages share travels as one file, not as a hundred.
            codeSplitting: {
              groups: [
                {
                  name: "common",
                  test: /apps\/web\/src\/(?!wiki\/|graph\/)|packages\/|node_modules\/(?:@base-ui|@floating-ui|@tanstack|react|react-dom|scheduler)\//,
                  minShareCount: 8,
                },
              ],
            },
          },
        },
      },
    },
  },
  server: { port: 4310, strictPort: true },
});
