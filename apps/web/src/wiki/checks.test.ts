import { expect, it } from "vitest";
import { publishChecks } from "./checks";

it("passes on only the checkbox change, even with pending edits to adjacent lines", () => {
  const live = "Original\n\n* [ ] Water\n* [x] Feed";
  const before = "Unpublished\n\n- [ ] Water\n- [x] Feed";
  const after = "More edits\n\n- [x] Water\n- [ ] Feed\n- [x] New";
  expect(publishChecks(live, before, after)).toBe(
    "Original\n\n* [x] Water\n* [ ] Feed",
  );
});

it("leaves ambiguous ticks, code samples and draft-only items private", () => {
  for (const text of ["- [ ] Same\n- [ ] Same", "~~~\n- [ ] Example\n~~~"]) {
    expect(
      publishChecks(text, text, text.replace("[ ]", "[x]")),
    ).toBeUndefined();
  }
  expect(publishChecks("- [ ] Old", "- [ ] New", "- [x] New")).toBeUndefined();
});
