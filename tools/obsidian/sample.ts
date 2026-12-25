import { mkdir, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { deflateSync } from "node:zlib";

/** A one-colour PNG, so the sample needs no binary files in the repository. */
function png(red: number) {
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    let crc = ~0;
    for (const byte of body) {
      crc ^= byte;
      for (let bit = 0; bit < 8; bit++)
        crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
    }
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length);
    body.copy(out, 4);
    out.writeUInt32BE(~crc >>> 0, body.length + 4);
    return out;
  };
  const head = Buffer.from([0, 0, 0, 8, 0, 0, 0, 8, 8, 2, 0, 0, 0]);
  const row = Buffer.concat([
    Buffer.from([0]),
    Buffer.alloc(24, Buffer.from([red, 90, 40])),
  ]);
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", head),
    chunk("IDAT", deflateSync(Buffer.concat(Array(8).fill(row)))),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

const front = (...lines: string[]) => `---\n${lines.join("\n")}\n---\n`;

/** An invented garden club's vault: every feature the import knows. */
export const sampleVault: Record<string, string | Buffer> = {
  "Home.md": `${front("title: Garden club", "tags: [index, club]", "aliases: [Start here, Club home]", "status: active", "created: 2026-03-01", "updated: 2026-11-20", "cssclasses:", "  - wide", "rating: 4.5", "publish: true")}
# Garden club

Welcome. Start with [[Watering plan]] or [[Plants/Tomato|the tomato page]].
See also [[watering plan]], [[Watering plan#Summer]] and [[Watering plan#Summer|the summer part]].
A page nobody wrote yet: [[Greenhouse ideas]] and again [[Greenhouse ideas|ideas]].
`,
  "Watering plan.md": `${front("tags:", "  - water", "  - plan/summer", "aliases:", '  - "Water: the plan"', "status: draft", "date: 2026-05-02", "due: 2026-06-01", 'related: "[[Tomato]]"', "nested:", "  deep:", "    - kept", "  other: 'yes'")}# Watering plan

## Summer

| Plant | How often | Page |
| --- | :-: | --- |
| Tomato | daily | [[Tomato\\|red one]] |
| Basil | twice | [[Basil]] |

## Winter

Almost never. ^winter-block

Back to [[#Summer]] and [[#Winter|the cold part]].
`,
  "Plants/Tomato.md": `${front("type: plant", "tags: vegetable, red", "Sun: full")}
Not the same heading as the file name.

![[tomato.png]]
![[tomato.png|300]]
![[tomato.png|Ripe one|200x100]]
![Drawn by hand](../Files/tomato.png)
![Small|120](../Files/leaf%20shape.png)

Text around ![[leaf shape.png]] an image.

![[Watering plan]]
![[Watering plan#Winter]]
[[Watering plan#^winter-block]]
`,
  "Plants/Basil.md": `# Basil

- [ ] sow
- [x] water
	- nested with a tab
* star list
1) paren list

==Highlight==, ~~strike~~, **bold**, _italic_, \`[[not a link]]\`, H<sub>2</sub>O.
`,
  "Plants/Notes.md": "Notes about plants. [[Tools/Notes]] is the other one.\n",
  "Tools/Notes.md":
    "Notes about tools. [[Notes]] is this one, [[Plants/Notes|that]] the other.\n",
  "Tools/Spade.md": `> [!note]
> A plain one.

> [!warning] Sharp edge
> Keep away from [[Basil]].

> [!gap]- Folded, own kind
> Nobody knows how old it is.
> - list inside

> [!question]
> Whose is it?

> [!tip]+ Only a title

> [!key-insight] A title with [[Tomato|a link]] and **bold**
> > [!danger] Inside
> > Deep text.

>[!info] No space
>Tight.

> An ordinary quote.
`,
  "Tools/Code.md": `# Code

\`\`\`bash
if [[ -f "$file" ]]; then echo "![[tomato.png]]"; fi
\`\`\`

~~~
[[Tomato]] stays
> [!gap] as text
~~~

Inline \`[a](Basil.md)\` and \`\`two \` ticks [[Basil]]\`\`, then [[Basil]].

> \`\`\`
> [[Tomato]]
> \`\`\`

- item
  \`\`\`dataview
  LIST FROM [[Tomato]]
  \`\`\`

An open \` tick and [[Tomato]].

\`\`\`mermaid
graph TD
  A --> B
\`\`\`
`,
  "Tools/Markdown links.md": `[Basil](../Plants/Basil.md), [spaces](<../Watering plan.md>), [encoded](../Watering%20plan.md#Summer),
[web](https://example.com/a_(b)), [mail](mailto:club@example.com), [gone](missing.md), [here](#place).
[A file](../Files/price%20list.pdf) and [titled](../Plants/Basil.md "Hover text").
Already Zack style: [x](/wiki/basil) and \\[\\[escaped\\]\\].
[[Price list.pdf]] ![[price list.pdf]] ![[price list.pdf#page=2]] [[tomato.png]]
[![[tomato.png]]](https://example.com)
`,
  "Tools/Windows lines.md":
    "---\r\ntags: [crlf]\r\naliases: Carriage\r\n---\r\n# Windows lines\r\n\r\nFirst [[Tomato]].\r\n\r\n> [!abstract] Short\r\n> Text\r\n\r\nEnd without a line break",
  "Tools/Byte order mark.md": "\uFEFF---\ntags: bom\n---\nText after a mark.\n",
  "Tools/Empty.md": "",
  "Tools/Only frontmatter.md": front("status: idea", "tags: []"),
  "Tools/Broken frontmatter.md": "---\ntags: [a\nno end\n\n[[Tomato]]\n",
  "Tools/Rule first.md": "Text\n\n---\n\nMore\n\n---\n",
  "Journal/2026/2026-05-01.md": `${front("date: 2026-05-01", "mood: good")}Sowed [[Basil]]. #spring #garden/bed\n\n%% hidden from readers %%\n`,
  "Journal/2026/2026-05-02.md":
    "Rain. See [[2026-05-01]] and [[Journal/2026/2026-05-01]].\n\nweather:: wet\n",
  "Journal/2025/2025-12-31.md": "The year ends. Next: [[2026-05-01|spring]].\n",
  "People/Ada Fern.md": `${front('title: "Ada Fern: treasurer"', "aliases: [Ada, Treasurer]", "tags: person")}Keeps the money. Friend of [[Ben Moss]].\n`,
  "People/Ben Moss.md":
    "Mows. Asked [[Ada]] and [[Treasurer|the treasurer]].\n",
  "People/Łukasz Żółty.md": "Accents: é, ß, ąę. [[Łukasz Żółty]]\n",
  "People/Садовник.md": "Другой алфавит. [[Tomato|томат]]\n",
  "Odd/Brackets [draft] (1).md": "[[Tomato|a [nested] label]] [[Basil|x]]y\n",
  "Odd/Math and footnotes.md":
    "Area $a^2$ and\n\n$$\n\\sum_{i} x_i\n$$\n\nA note[^1].\n\n[^1]: With [[Basil]].\n\n<!-- comment [[Tomato]] -->\n\n<div>raw</div>\n",
  "Odd/Spacing.md":
    "\n\n\n   \nStarts late.   \nTwo spaces  \n\n\n\nEnds late.\n\n\n",
  "Odd/Long aliases.md": `${front("aliases:", ...Array.from({ length: 23 }, (_, n) => `  - Name ${n + 1}`), `  - ${"long ".repeat(20).trim()}`)}Many names.\n`,
  "Odd/A & B, 100%.md":
    "Signs. [[A & B, 100%]] [link](A%20&%20B,%20100%25.md)\n",
  "Odd/fuer-agenten.md": "The address of this one is taken in Zack.\n",
  "Odd/Zero byte.md": "One \0 byte and [[Basil]].\n",
  "Odd/Not text.md": Buffer.from([0x54, 0xff, 0xfe, 0x00, 0x41]),
  "Files/tomato.png": png(200),
  "Files/leaf shape.png": png(20),
  "Files/price list.pdf": Buffer.from("%PDF-1.4\n% invented\n%%EOF\n"),
  "Files/nobody links here.txt": "Loose file\n",
  "Files/empty.txt": "",
  "Board.canvas": `${JSON.stringify({ nodes: [{ id: "1", type: "file", file: "Home.md", x: 0, y: 0, width: 1, height: 1 }], edges: [] })}\n`,
  "Table.base": "views:\n  - type: table\n    name: Table\n",
  ".obsidian/app.json": "{}\n",
};

export async function writeVault(
  root: string,
  files: Record<string, string | Buffer>,
) {
  for (const [path, data] of Object.entries(files)) {
    await mkdir(dirname(join(root, path)), { recursive: true });
    await writeFile(join(root, path), data);
  }
}

/** Many plain notes with links, for speed. */
export function largeVault(count: number) {
  const files: Record<string, string> = {};
  const name = (n: number) => `Topic ${n % 30}/Note ${n}`;
  for (let n = 0; n < count; n++)
    files[`${name(n)}.md`] = [
      front(
        `title: Note ${n}`,
        `tags: [topic-${n % 30}, bulk]`,
        "status: active",
        "source: invented",
      ),
      `# Note ${n}`,
      "",
      ...Array.from({ length: 12 }, (_, part) =>
        [
          `## Part ${part}`,
          "",
          `Paragraph ${part} of note ${n} links to [[Note ${(n * 7 + part * 13) % count}]] and [[Note ${(n + part + 1) % count}#Part 3|its neighbour]]. ${"Some more invented words follow here. ".repeat(6)}`,
          "",
          ...(part % 4 ? [] : ["> [!summary] In short", "> One line.", ""]),
        ].join("\n"),
      ),
    ].join("\n");
  return files;
}
