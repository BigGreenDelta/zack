import { expect, it } from "vitest";
import { markdownBlocks } from "../../packages/core/src/markdown-text.ts";
import { details } from "./details.ts";
import { addDetails, readFields } from "./markdown.ts";

const links = {
  resolve: (name: string) =>
    ({
      Tomato: { kind: "note" as const, slug: "tomato" },
      Index: { kind: "note" as const, slug: "index", leftOut: true },
      "plan.pdf": { kind: "file" as const, id: "11111111", image: false },
    })[name],
};
const of = (...lines: string[]) =>
  details(readFields(`---\n${lines.join("\n")}\n---\n`), links);

type Shown = { type: string; text?: string; raw: string; tokens?: Shown[] };
/** What a reader sees: the text of the blocks without their marks. */
const seen = (tokens: Shown[]): string =>
  tokens
    .map((token) =>
      token.tokens
        ? seen(token.tokens)
        : "items" in token
          ? seen(token.items as Shown[])
          : (token.text ?? ""),
    )
    .join("");

it("shows what the properties say", () => {
  const { text, unresolved, places } = of(
    "type: source",
    "title: Not again",
    "url: https://example.com/a_b_c?x=1",
    "source: video",
    "author: Ada *Fern* and [[Tomato|the red one]]",
    "status: seed",
    "confidence: high",
    "updated: 2026-05-02",
    "created: 2026-05-01",
    "date_published: 2026-04-30",
    "meeting_date: 2026-04-29",
    "tags: [club, plan/summer]",
    "rating: 4",
    "key_claims:",
    '  - "Ripe after [[Tomato#Weeks|eight weeks]]"',
    '  - "1. is no list"',
    "sources:",
    "  - https://example.com/a_b_c?x=1",
    "  - https://example.com/more",
    '  - "[[Tomato]]"',
    "related:",
    '  - "[[Tomato]]"',
    '  - "[[Index]]"',
    '  - "[[Nobody wrote it]]"',
    '  - "[[plan.pdf]]"',
  );
  expect(text).toBe(`## Details

- Source: <https://example.com/a_b_c?x=1> (video)
- Author: Ada \\*Fern\\* and [the red one](/wiki/tomato)
- Created: 2026-05-01
- Published: 2026-04-30
- Updated: 2026-05-02
- Meeting date: 2026-04-29
- Type: source
- Status: seed
- Confidence: high
- Tags: #club, #plan/summer

### Key claims

- Ripe after [eight weeks](/wiki/tomato#Weeks)
- 1\\. is no list

### Sources

- <https://example.com/more>
- [Tomato](/wiki/tomato)

### Related pages

- Nobody wrote it
- [plan.pdf](/api/v1/files/11111111)`);
  expect(unresolved).toEqual(["Nobody wrote it"]);
  expect(places).toBe(1);
});

it("leaves out what is empty", () => {
  for (const lines of [
    ["title: Only a name", "rating: 3"],
    ["tags: []", "status:", "author: ~", "created: null", 'url: ""'],
    ["related:", "  -", '  - "[[Index]]"'],
  ])
    expect(of(...lines).text).toBe("");
  expect(of("tags: []", "status: seed", "related: []").text).toBe(
    "## Details\n\n- Status: seed",
  );
  expect(of("source: a book").text).toContain("- Source: a book");
});

it("shows a property's text as it was written", () => {
  for (const claim of [
    "a * b and *c* and **d**",
    "snake_case, _both_, __init__ and F:\\Games\\_x\\[y]",
    "- a list",
    "# a heading",
    "> a quote",
    "3) three",
    "--- a line",
    "~~~ and `code` and ```",
    "<world id> & &amp; <!-- hidden -->",
    "[a](b) [ ] ![x](y)",
    "~40% to ~5%, then ~~gone~~",
    "| a | b |",
    "$5 and $6",
  ]) {
    const { text } = details({ key_claims: [claim, "x"] }, links);
    const blocks = markdownBlocks(text) as Shown[];
    expect(seen(blocks)).toBe(`DetailsKey claims${claim}x`);
  }
});

it("is a section of its own after any page", () => {
  const last = "## Details\n\n- Status: seed";
  for (const text of [
    "Text",
    "Text\n",
    "- a list\n  - deeper",
    "> a quote",
    "```sh\nnobody closed it",
    "~~~~\n```\nnobody closed it\n",
    "- in a list\n  ```\n  open",
    "> ```\n> open",
    "| a |\n| --- |\n| b |",
    "An open ` tick",
  ]) {
    const page = addDetails(text, last);
    const blocks = markdownBlocks(page) as Shown[];
    expect(
      blocks.filter(
        ({ type, text }) => type === "heading" && text === "Details",
      ),
      page,
    ).toHaveLength(1);
    expect(page.endsWith(`\n\n${last}`), page).toBe(true);
  }
  expect(addDetails("", last)).toBe(last);
  expect(addDetails("Text", "")).toBe("Text");
});
