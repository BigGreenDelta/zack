import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, it } from "vitest";
import { importVault } from "./import.ts";
import {
  banner,
  convertNote,
  readFields,
  restorePage,
  setField,
  tagsOf,
} from "./markdown.ts";
import { largeVault, writeVault } from "./sample.ts";

it("undoes every step for text made of awkward pieces", () => {
  const links = {
    resolve: (name: string) =>
      /^(?:one|two)$/i.test(name)
        ? { kind: "note" as const, slug: name.toLowerCase() }
        : name === "p.png"
          ? { kind: "file" as const, id: "11111111-1111", image: true }
          : undefined,
    noteName: (slug: string) => ({ one: "One", two: "Two" })[slug],
    fileName: () => ({ name: "p.png", image: true }),
  };
  const pieces = [
    "[[One]]",
    "[[one|One]]",
    "[[Two#A b|x]]",
    "![[p.png]]",
    "![[p.png|9]]",
    "[[p.png]]",
    "[[nope]]",
    "[a](two.md)",
    "[a](/wiki/one)",
    "\\[\\[q\\]\\]",
    "`",
    "``",
    "```\n",
    "~~~",
    "\n",
    "\n\n",
    "> ",
    ">",
    "[!gap] t",
    "[!note]",
    "[!tip]-",
    "| ",
    "\\|",
    "[",
    "]",
    "(",
    ")",
    "!",
    "**",
    "\r\n",
    "# T\n",
    "---\n",
    "a: b\n",
    "- ",
    "    ",
    "%%",
    "\\",
    "text ",
    "$",
    "](x)",
    "|",
  ];
  let seed = 7;
  const next = (max: number) => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return Math.floor((seed / 2147483648) * max);
  };
  let whole = 0;
  for (let n = 0; n < 4000; n++) {
    const note = Array.from(
      { length: 1 + next(14) },
      () => pieces[next(pieces.length)],
    ).join("");
    const { page, kept } = convertNote(note, "T", "T.md", "t", links);
    if (kept.full !== undefined) whole++;
    expect(kept.full ?? restorePage(page, kept, links)).toBe(note);
    // The same with the section at the end, also after an edit around it.
    const last = "## Details\n\n- Source: [One](/wiki/one)";
    const final = convertNote(note, "T", "T.md", "t", links, last);
    const back = (text: string) =>
      final.kept.full ?? restorePage(text, final.kept, links);
    expect(final.page.endsWith(last)).toBe(true);
    expect(back(final.page)).toBe(note);
    expect(back(`${final.page}\n`)).not.toContain("Details");
    expect(final.kept.full === undefined).toBe(kept.full === undefined);
  }
  // The steps themselves do it; keeping the text whole is the exception.
  expect(whole).toBeLessThan(200);
});

it("leaves a callout head in the middle of a quote as text", () => {
  const links = {
    resolve: () => undefined,
    noteName: () => undefined,
    fileName: () => undefined,
  };
  const note =
    "> Water early.\n> [!gap] Not measured\n\n> [!gap] Not measured\n\n> a\n> > [!gap] Inside\n";
  const { page, kept } = convertNote(note, "T", "T.md", "t", links, "");
  expect(page).toBe(
    "> Water early.\n> [!gap] Not measured\n\n> [!NOTE]\n> **Not measured**\n\n> a\n> > [!NOTE]\n> > **Inside**\n",
  );
  expect(restorePage(page, kept, links)).toBe(note);
});

it("reads and changes properties", () => {
  const head =
    "---\ntitle: 'It''s'\ntags: [\"a, b\", '#c']\nlist:\n- x\n- \"y: z\"\nurl: https://example.com/#x\nn: 1 # note\n---\n";
  const fields = readFields(head);
  expect(fields).toEqual({
    title: "It's",
    tags: ["a, b", "#c"],
    list: ["x", "y: z"],
    url: "https://example.com/#x",
    n: "1",
  });
  expect(tagsOf(fields)).toEqual(["a, b", "c"]);
  expect(setField(head, "list", ["q"])).toBe(
    head.replace('- x\n- "y: z"\n', "  - q\n"),
  );
  expect(setField("", "title", "New")).toBe("---\ntitle: New\n---\n");
  expect(banner("a.md", { up: "[[X]]", status: "[[A|b]]" })).toContain(
    "Status: b",
  );
});

it("knows the names the large vault gives", async () => {
  const large = await mkdtemp(join(tmpdir(), "large-"));
  await writeVault(large, largeVault(1500));
  const report = await importVault({ folder: large, dryRun: true });
  expect(report).toMatchObject({
    notes: 1500,
    folders: 30,
    unresolved: [],
    keptWhole: [],
  });
});
