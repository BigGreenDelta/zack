import { describe, expect, it } from "vitest";
import { parseFrontmatter } from "../docs.ts";
import { compileTeamSkill, renderTeamManifest } from "./team.ts";

type Page = Parameters<typeof compileTeamSkill>[0];
const page: Page = {
  slug: "vat",
  title: "VAT",
  updatedAt: "2026-03-01T00:00:00Z",
  verifiedAt: null,
  archivedAt: null,
  factFlag: null,
  aliases: [],
  kind: "note",
  bodyMd: "Current rates",
  standMd: "Current law",
  agentNotes: "Review thresholds",
  playbook: null,
};
const book = {
  ...page,
  slug: "invoices",
  title: "Invoices",
  kind: "playbook" as const,
  bodyMd: "[[vat|Rates]] [[old]] [[archived]] [[../unsafe]] [[Z-42]]",
  playbook: {
    purpose: "Review invoices.",
    whenToUse: 'Invoices: "domestic"\n---\nhooks: # tax',
    requires: ["Country"],
    steps: [
      { title: "EU vendors", body: "Check [[eu]]", requiresApproval: true },
    ],
  },
};

describe("team skills", () => {
  it("quotes YAML scalars, keeps decisions conditional and looks up live cases", () => {
    const { files, description } = compileTeamSkill(
      { ...book, slug: "123" },
      [],
    );
    const md = files["SKILL.md"];
    expect(parseFrontmatter(md).meta).toEqual({ name: "123", description });
    expect(JSON.parse(md.split("\n")[2].slice("description: ".length))).toBe(
      'Invoices: "domestic" --- hooks: # tax',
    );
    for (const text of [
      "Country",
      "EU vendors",
      "approval",
      "Verlauf",
      "zack search",
      "zack prime",
    ])
      expect(md).toContain(text);
    expect(md).not.toContain("Current law");
  });

  it("resolves labeled links, aliases and step links and excludes unrelated and archived pages", () => {
    const ref = {
      ...page,
      updatedAt: "2026-04-01T00:00:00Z",
      verifiedAt: page.updatedAt,
      factFlag: "Check rates",
    };
    const { files, updatedAt } = compileTeamSkill(book, [
      ref,
      { ...page, slug: "eu" },
      { ...page, slug: "renamed", aliases: ["old"] },
      { ...page, slug: "archived", archivedAt: page.updatedAt },
      { ...page, slug: "other" },
    ]);
    expect(Object.keys(files).sort()).toEqual([
      "SKILL.md",
      "references/eu.md",
      "references/renamed.md",
      "references/vat.md",
    ]);
    expect(updatedAt).toBe(ref.updatedAt);
    expect(files["SKILL.md"]).toContain("references/vat.md");
    for (const text of [
      ref.updatedAt,
      ref.verifiedAt,
      ref.factFlag,
      "Current rates",
      "Current law",
      "Review thresholds",
    ])
      expect(files["references/vat.md"]).toContain(text);
  });

  it("keeps oversized rules accessible without replacing an existing reference", () => {
    const body = `${"Tax\n".repeat(400)}last rule [[playbook]]`;
    const { files } = compileTeamSkill(
      {
        ...book,
        playbook: { ...book.playbook, steps: [{ title: "Tax", body }] },
      },
      [{ ...page, slug: "playbook" }],
    );
    expect(files["SKILL.md"].split("\n").length).toBeLessThanOrEqual(350);
    expect(files["SKILL.md"]).toContain("references/playbook-2.md");
    expect(files["SKILL.md"]).toContain("Verlauf");
    expect(files["references/playbook-2.md"]).toContain("last rule");
    expect(files["references/playbook.md"]).toContain("Current law");
  });

  it.each(["../bad", "a/b", "A", "-bad", "a".repeat(81)])(
    "rejects slug %s",
    (slug) => {
      expect(() => compileTeamSkill({ ...book, slug }, [])).toThrow();
    },
  );

  it("orders the manifest consistently and detects reference-only changes", () => {
    const first = compileTeamSkill(book, [page]);
    const second = compileTeamSkill({ ...book, slug: "other" }, []);
    const manifest = renderTeamManifest([second, first]);
    expect(manifest).toEqual(renderTeamManifest([first, second]));
    expect(manifest.version).toMatch(/^[a-f0-9]{64}$/);
    expect(manifest.skills[0].files).toEqual(["SKILL.md", "references/vat.md"]);
    expect(
      renderTeamManifest([
        compileTeamSkill(book, [{ ...page, factFlag: "changed" }]),
        second,
      ]).version,
    ).not.toBe(manifest.version);
  });
});
