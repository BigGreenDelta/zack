import { getSchema, type JSONContent } from "@tiptap/core";
import { expect, it } from "vitest";
import { documentExtensions } from "../wiki/editor/extensions";
import { textOf } from "../wiki/editor/nodes";
import { commentBody } from "./comment";
import { descriptionBody } from "./description";
import { storedDocument } from "./document";

const text = (
  text: string,
  ...marks: NonNullable<JSONContent["marks"]>
): JSONContent => ({ type: "text", text, marks });
const link = (url: string) =>
  text(url, {
    type: "link",
    attrs: { href: url.startsWith("www.") ? `https://${url}` : url },
  });
const paragraph = (...content: JSONContent[]) => ({
  type: "paragraph",
  content,
});
const pending = "https://example.org/b";

it.each([
  ["paragraph", "~anna/x", " at ", " and "],
  ["bulletList", "__init__.py", "see ", " now"],
  ["orderedList", "_next/app", "open ", " first"],
  ["blockquote", "__init__.py", "see ", " and "],
])(
  "keeps the first link when the last URL in a %s is still plain text",
  (type, path, before, after) => {
    const url = `https://example.org/${path}`;
    const first = [text(before), link(url), text(after)];
    const item = (...inline: JSONContent[]) => ({
      type: "listItem",
      content: [paragraph(...inline)],
    });
    const block =
      type === "paragraph"
        ? paragraph(text("Look", { type: "bold" }), ...first, text(pending))
        : type === "blockquote"
          ? { type, content: [paragraph(...first, text(pending))] }
          : {
              type,
              content: [
                item(...first),
                item(
                  text((type === "bulletList" ? "and " : "then ") + pending),
                ),
              ],
            };
    const doc = { type: "doc", content: [block] };
    const body = commentBody(doc);
    expect(body).toContain(url);
    const back = storedDocument(body);
    expect(textOf(back)).toBe(textOf(doc));
    expect(hrefs(back)).toEqual([url, pending]);
  },
);

function hrefs(node: JSONContent): string[] {
  return [
    ...(node.marks ?? [])
      .filter((mark) => mark.type === "link")
      .map((mark) => mark.attrs?.href),
    ...(node.content ?? []).flatMap(hrefs),
  ];
}

function typedDocuments(seed: number) {
  const rnd = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const r = (n: number) => Math.floor(rnd() * n);
  const pick = <T>(a: T[]) => a[r(a.length)];
  const urls = [
    "https://example.org/~anna/x",
    "https://example.org/__init__.py",
    "https://example.org/_next/app",
    "https://example.org/b",
    "https://example.org/a?x=1&y=2",
    "https://example.org/Foo_(bar)",
    "https://example.org/a_b_c",
    "www.example.org/_x/y",
  ];
  const words = [
    "alpha",
    "the",
    "__init__",
    "__name__",
    "src/__init__.py",
    "a_b",
    "2*3*4",
    "5 * 3",
    "*.ts",
    "<anna@example.org>",
    "a < b",
    "AT&T",
    "C:\\temp",
    "it's",
    "~5",
    "[x](y)",
    "![shot]",
    "x==y",
    "#12",
    "|",
    "`",
    "привет",
    "**kwargs",
    "(ok)",
    "->",
    "<div>",
    "&lt;",
  ];
  function inline(): JSONContent[] {
    const out: JSONContent[] = [text(pick(["See ", "Look at ", "Now "]))];
    for (let i = r(5); i >= 0; i--) {
      const k = r(9);
      const last = i === 0;
      if (k < 4) out.push(text(`${pick(words)} ${pick(words)}`));
      else if (k < 7) {
        const u = pick(urls);
        out.push(last && r(2) ? text(u) : link(u));
      } else
        out.push(
          text(pick(["bold", "two words", "__init__", "a_b"]), {
            type: pick(["bold", "italic", "code", "strike"]),
          }),
        );
      if (!last) out.push(text(" "));
    }
    return out;
  }
  const p = () => paragraph(...inline());
  const list = (type: string) => ({
    type,
    ...(type === "orderedList" ? { attrs: { start: 1 } } : {}),
    content: Array.from({ length: 1 + r(3) }, () => ({
      type: type === "taskList" ? "taskItem" : "listItem",
      ...(type === "taskList" ? { attrs: { checked: false } } : {}),
      content: [
        p(),
        ...(r(5)
          ? []
          : [
              {
                type: "bulletList",
                content: [{ type: "listItem", content: [p()] }],
              },
            ]),
      ],
    })),
  });
  return (): JSONContent => ({
    type: "doc",
    content: Array.from({ length: 1 + r(3) }, () =>
      pick([
        p,
        p,
        p,
        () => list("bulletList"),
        () => list("orderedList"),
        () => list("taskList"),
        () => ({ type: "blockquote", content: [p()] }),
        () => ({ type: "heading", attrs: { level: 2 }, content: inline() }),
      ])(),
    ),
  });
}

// N2: an unmatched delimiter can pair with one on a
// later line when adjacent paragraphs are read as one Markdown block.
function crossLineDelimiters(doc: JSONContent) {
  let lines: string[] = [];
  for (const block of doc.content ?? []) {
    if (block.type !== "paragraph") {
      lines = [];
      continue;
    }
    const line = textOf(block);
    for (const sign of ["*", "`", "=="]) {
      if (
        lines.some((previous) => previous.includes(sign)) &&
        (line.includes(sign) ||
          block.content?.some((child) =>
            child.marks?.some((mark) =>
              sign === "`"
                ? mark.type === "code"
                : sign === "*" && ["bold", "italic"].includes(mark.type),
            ),
          ))
      )
        return true;
    }
    lines.push(line);
  }
  return false;
}

it("shows what was typed after writing and reading generated documents", () => {
  const generate = typedDocuments(5);
  const schema = getSchema(documentExtensions());
  for (let i = 0; i < 500; i++) {
    const doc = generate();
    if (!crossLineDelimiters(doc)) {
      const saved = commentBody(doc);
      const back = storedDocument(saved);
      // The reader joins adjacent paragraphs with a newline.
      expect(textOf(back).replaceAll("\n", ""), saved).toBe(textOf(doc));
    }
    const edited = schema.nodeFromJSON(doc);
    const description = descriptionBody("", edited);
    expect(
      textOf(storedDocument(description)).replaceAll("\n", ""),
      description,
    ).toBe(textOf(doc));
    expect(descriptionBody(description, edited)).toBe(description);
  }
});
