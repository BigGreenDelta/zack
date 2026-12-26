import { expect, it } from "vitest";
import { browserOnly, manifest } from "../src/index.ts";
import { groupedMcpManifest } from "../src/mcp.ts";

it("keeps corrections out of both agent catalogs", () => {
  const grouped = groupedMcpManifest(manifest);
  for (const name of ["comment.edit", "idea.comment.edit"]) {
    expect(browserOnly.has(name)).toBe(true);
    expect(manifest.find((op) => op.name === name)?.mcp).toBe("code-only");
    expect(grouped.some((op) => op.name === name)).toBe(false);
  }
});
