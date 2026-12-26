import { describe, expect, it } from "vitest";
import { mergeMarkdown } from "../src/merge-markdown.ts";

const join = (blocks: string[]) => blocks.join("\n\n");

describe("mergeMarkdown", () => {
  it.each([
    ["a", "a", "b", "b"],
    ["a", "b", "a", "b"],
    ["a", "b", "b", "b"],
    ["a b", "a B", "A b", null],
    ["a", "", "b", null],
    ["a", "b", "", null],
    ["a", "", "", ""],
    ["", "a", "b", "b|a"],
    ["a|b", "a|m|b", "a|t|b", "a|t|m|b"],
    ["a|b", "a|m|b", "a|m|b", "a|m|b"],
    ["a|b", "a|m|b", "a|B", "a|m|B"],
    ["a|b", "a", "A|b", "A"],
    ["a|b|c", "a", "A|b", "A"],
    ["a|b|c", "a", "a|B|c", null],
    ["a|b\n", "A|b\n", "a|B\n", "A|B\n"],
    ["\na|b", "\na|B", "\nA|b", "\nA|B"],
    ["a|b", "A|b\n", "a|B\n\n", null],
    ["a|b|c", "A|B|c", "a|B|C", "A|B|C"],
    ["a|b|c", "a|&nbsp;|b|c", "a|b|&nbsp;|c", "a|&nbsp;|b|&nbsp;|c"],
    [
      "a|&nbsp;|b|c",
      "a|&nbsp;|B|c",
      "a|&nbsp;|b|&nbsp;|c",
      "a|&nbsp;|B|&nbsp;|c",
    ],
    ["a|&nbsp;|b", "a|&nbsp;|mine", "a|&nbsp;|theirs", null],
    ["a|a", "A|a", "a|B", null],
    ["a|b", "b|a", "a|B", null],
    ["a|b", "a|x|y|b", "a|y|z|b", null],
    ["a|b", "a|x|b", "x|a|b", null],
    ["a|b", "~~~|b", "a|B", null],
    ["Title\n=====|body", "Title\n=====|new", "# New|body", "# New|new"],
    ["a\nb|c", "A\nb|c", "a\nB|c", null],
    ["- a\n- b", "- A\n- b", "- a\n- B", "- A\n- B"],
    ["a|b", "a|b|- one\n- ", "A|b", "A|b|- one\n- "],
    ["a|- b", "A|- b", "a|- b ", "A|- b "],
    ["- a\n- b|end", "- a\n- b\n-|end", "- A\n- b|end", "- A\n- b\n-|end"],
    ["- a\n- b |end", "- a\n- b x|end", "- A\n- b|end", "- A\n- b x|end"],
    [
      "- [ ] a|end",
      "- [ ] a\n- [ ] |end",
      "- [x] a|end",
      "- [x] a\n- [ ] |end",
    ],
    ["1. a\n1. b", "1. a\n1. b\n1. c", "1. A\n1. b", "1. A\n1. b\n1. c"],
    ["* a\r\n* b", "* a\r\n* b\r\n* c", "* A\r\n* b", "* A\r\n* b\r\n* c"],
    ["1. a\n2. b", "1. A\n2. b", "1. a\n2. B", "1. A\n2. B"],
    ["- a\n  - b", "- A\n  - b", "- a\n  - B", "- A\n  - B"],
    ["* a\n* b\n* c", "- A\n- b\n- c", "- a\n- b\n- C", "* A\n* b\n* C"],
    ["+ a\n+ b", "- x\n- a\n- b", "- a\n- B", "+ x\n+ a\n+ B"],
    ["* a\n* b", "- a\n- mine", "* a\n* theirs", null],
    ["* p\n  * a", "- p\n  - a\n- next", "- p\n  - A", "* p\n  * A\n* next"],
    ["1. a\n2. b", "1. a\n2. x\n3. mine", "1. a\n2. theirs", null],
    ["1. a\n2. b\n3. c", "1. a\n2. c", "1. a\n2. b\n3. C", "1. a\n2. C"],
    ["1. a\n2. b\n3. c", "1. b\n2. c", "1. a\n2. b\n3. C", "1. b\n2. C"],
    [
      "8) a\n9) b\n10) c",
      "8. a\n9. x\n10. b\n11. c",
      "8. a\n9. b\n10. C",
      "8) a\n9) x\n10) b\n11) C",
    ],
    [
      "1. a\n2. b",
      "1. a\n2. x\n3. b",
      "1. a\n2. b\n3. y",
      "1. a\n2. x\n3. b\n4. y",
    ],
    [
      "- p\n  - a\n  - b",
      "- p\n  - A\n  - b",
      "- p\n  - a\n  - B",
      "- p\n  - A\n  - B",
    ],
    [
      "- a\n  - a\n- b",
      "- A\n  - a\n- b",
      "- a\n  - B\n- b",
      "- A\n  - B\n- b",
    ],
    [
      "9. p\n   - a\n   - b",
      "9. x\n10. p\n    - a\n    - b",
      "9. p\n   - A\n   - b",
      "9. x\n10. p\n    - A\n    - b",
    ],
    [
      "1. a\n2. b\n3. c",
      "1. a\n2. x\n3. b\n4. c",
      "1. a\n2. B\n3. c",
      "1. a\n2. x\n3. B\n4. c",
    ],
    ["- a \n- b", "- a\n- b", "- a \n- B", "- a\n- B"],
    [
      "- p\n  - a\n- q\n  - b",
      "- p\n  - a",
      "- p\n  - a\n- q\n  - b\n  - child",
      null,
    ],
    [
      "- p\n  - a",
      "- p\n  - a\n  - child",
      "- p\n  - a\n- next",
      "- p\n  - a\n  - child\n- next",
    ],
    [
      "- a\n- Mid\n- c",
      "- A\n- Mid\n- c",
      "- a\n- Mid\\\n\n- c",
      "- A\n- Mid\\\n\n- c",
    ],
    [
      "- a\n- Mid\n- c",
      "- A\n- Mid\n- c",
      "- a\n- Mid\\\ntyped\n- c",
      "- A\n- Mid\\\ntyped\n- c",
    ],
    [
      "- a\n- b\n  - c",
      "- A\n- b\n  - c",
      "- a\n- b\n  - C",
      "- A\n- b\n  - C",
    ],
    ["- a|end", "- a\n- typed|end", "- a|new|end", "- a\n- typed|new|end"],
    [
      "first|- one\n- two",
      "first added|- new|- one\n- two",
      "first|- one\n- changed",
      "first added|- new|- one\n- changed",
    ],
  ])("%s with %s and %s", (base, mine, theirs, want) => {
    const read = (s: string) => join(s.split("|"));
    expect(mergeMarkdown(read(base), read(mine), read(theirs))).toBe(
      want === null ? null : read(want),
    );
  });

  it.each([
    ["a|b|c", "a|mine|c", "A|theirs|C", "A|mine|C"],
    ["a|b|c", "a|c", "A|theirs|C", "A|C"],
    ["a|b|c", "a|mine|c", "A|b|c|extra", "A|mine|c|extra"],
    ["a|b|c", "a|mine|c", "a|extra|b|C", "a|extra|mine|C"],
    ["a|b|c", "a|mine|c", "a|c|extra", "a|mine|c|extra"],
    ["- a\n- b", "- a\n- mine", "- A\n- theirs", "- A\n- mine"],
  ])(
    "keeps mine only for overlapping edits in %s with %s and %s",
    (base, mine, theirs, want) => {
      const read = (s: string) => join(s.split("|"));
      expect(mergeMarkdown(read(base), read(mine), read(theirs), true)).toBe(
        read(want),
      );
    },
  );

  it.each(["- ", "-", "- [ ] ", "2. "])(
    "lets two writers open and then fill separate empty items (%s)",
    (marker) => {
      const first = marker === "2. " ? "1. " : `${marker.trimEnd()} `;
      const page = (left = "", right = "") =>
        join([`${first}one${left}`, "Other", `${first}two${right}`]);
      const empty = `\n${marker}`;
      const both = page(empty, empty);
      expect(mergeMarkdown(page(), page(empty), page("", empty))).toBe(both);
      const left = `\n${marker.trimEnd()} left`;
      const right = `\n${marker.trimEnd()} right`;
      expect(mergeMarkdown(both, page(left, empty), page(empty, right))).toBe(
        page(left, right),
      );
    },
  );

  it.each([
    "~~~\none\n\ntwo\n~~~",
    "> [!TIP]\n> one\n>\n> two",
    "| col |\n| --- |\n| one |\n| two |",
  ])("keeps %s atomic", (block) => {
    const mine = block.replace("one", "local");
    const theirs = block.replace("two", "remote");
    expect(mergeMarkdown(block, mine, theirs)).toBeNull();
    expect(
      mergeMarkdown(
        join([block, "end"]),
        join([mine, "end"]),
        join([block, "END"]),
      ),
    ).toBe(join([mine, "END"]));
  });

  it("combines random disjoint replacements, removals and insertions exactly once", () => {
    let seed = 83;
    const random = (limit: number) => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return seed % limit;
    };
    for (let trial = 0; trial < 500; trial++) {
      const base = Array.from(
        { length: 2 + random(24) },
        (_, i) => `text ${i}`,
      );
      const mine: string[] = [],
        theirs: string[] = [],
        both: string[] = [];
      for (const text of base) {
        const side = random(3);
        const edit = [[], [`new ${text}`], [`extra ${text}`, text]][random(3)];
        mine.push(...(side === 1 ? edit : [text]));
        theirs.push(...(side === 2 ? edit : [text]));
        both.push(...(side ? edit : [text]));
      }
      expect(mergeMarkdown(join(base), join(mine), join(theirs))).toBe(
        join(both),
      );
    }
  });
});
