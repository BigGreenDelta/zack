import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmod,
  mkdir,
  mkdtemp,
  readFile,
  rename,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { manifest, skillSetBundle } from "@zack/core";
import pkg from "./package.json";

const dist = fileURLToPath(new URL("./dist/", import.meta.url));
const sha =
  process.env.ZACK_GIT_SHA ||
  process.env.RAILWAY_GIT_COMMIT_SHA ||
  execFileSync("git", ["rev-parse", "HEAD"], {
    cwd: import.meta.dirname,
    encoding: "utf8",
  }).trim();
if (!/^[a-f0-9]{7,64}$/i.test(sha))
  throw new Error("Set ZACK_GIT_SHA to a commit hash.");
const version = `${pkg.version}+git.${sha.slice(0, 12)}`;
const bundle = `zack-${version}.mjs`;
const tarball = `zack-${version}.tgz`;
await mkdir(dist, { recursive: true });

// The bundled agent skills adapt MIT-licensed passages; their copyright and
// permission notices travel inside the executable that install.sh downloads.
const credits = await readFile(
  new URL("../../docs/agents/CREDITS.md", import.meta.url),
  "utf8",
);
const notice = credits.slice(credits.indexOf("## MIT License"));
if (!notice.startsWith("## MIT License") || notice.includes("*/"))
  throw new Error("docs/agents/CREDITS.md lacks a usable MIT notice block.");
// The package tarball carries Zack's licence and the notices of the
// JavaScript packages bundled into zack.mjs.
const packageNotices = {
  LICENSE: new URL("../../LICENSE", import.meta.url),
  "THIRD_PARTY_NOTICES.txt": new URL(
    "../../apps/web/public/third-party-notices.txt",
    import.meta.url,
  ),
};

const stage = await mkdtemp(join(tmpdir(), "zack-package-"));
try {
  const built = await Bun.build({
    entrypoints: [new URL("./src/main.ts", import.meta.url).pathname],
    target: "node",
    outdir: stage,
    naming: "zack.mjs",
    banner: `/*! Zack is MIT-licensed. The notices for the bundled JavaScript packages are in THIRD_PARTY_NOTICES.txt in the npm package and at /third-party-notices.txt on every Zack server.\n\nThird-party notices for Zack's bundled agent skills\n${notice}*/`,
    plugins: [
      {
        name: "embed-zack-catalog",
        setup(build) {
          // Bundle JSONC's ESM entry. The UMD wrapper calls require through
          // a factory parameter, hiding the internal imports from the bundler.
          build.onResolve({ filter: /^jsonc-parser$/ }, () => ({
            path: Bun.resolveSync(
              "jsonc-parser/lib/esm/main.js",
              import.meta.dir,
            ),
          }));
          build.onLoad({ filter: /[/\\]embedded\.ts$/ }, () => ({
            contents: `export const embeddedManifest = ${JSON.stringify(manifest)};
export const embeddedVersion = ${JSON.stringify(version)};`,
            loader: "js",
          }));
          build.onLoad({ filter: /[/\\]embedded-skills\.ts$/ }, () => ({
            contents: `export const embeddedSkillSet = ${JSON.stringify(skillSetBundle(version))};`,
            loader: "js",
          }));
        },
      },
    ],
  });
  if (!built.success)
    throw new AggregateError(built.logs, "The Zack CLI build failed.");
  const executable = join(stage, "zack.mjs");
  const bytes = await readFile(executable);
  await chmod(executable, 0o755);
  for (const [name, source] of Object.entries(packageNotices))
    await writeFile(join(stage, name), await readFile(source));
  await writeFile(
    join(stage, "package.json"),
    JSON.stringify({
      name: pkg.name,
      version,
      engines: pkg.engines,
      bin: { zack: "./zack.mjs" },
      files: ["zack.mjs", ...Object.keys(packageNotices)],
    }),
  );
  const [pack] = JSON.parse(
    execFileSync("npm", ["pack", "--ignore-scripts", "--json"], {
      cwd: stage,
      encoding: "utf8",
    }),
  );
  for (const [file, contents] of [
    [bundle, bytes],
    [tarball, await readFile(join(stage, pack.filename))],
    [
      "manifest.json",
      JSON.stringify({
        version,
        sha256: createHash("sha256").update(bytes).digest("hex"),
        bundle: `/cli/${bundle}`,
        tarball: `/cli/${tarball}`,
      }),
    ],
  ] as const) {
    await writeFile(join(dist, `${file}.tmp`), contents);
    await rename(join(dist, `${file}.tmp`), join(dist, file));
  }
} finally {
  await rm(stage, { recursive: true, force: true });
}
