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

it.each([
  [
    "# Release 1\n\n- [ ] Backup",
    "# Release 1\n\nDone.\n\n# Release 2\n\n- [ ] Backup",
  ],
  [
    "# Week 1\n\n## Work\n\n- [ ] Backup",
    "# Week 2\n\n## Work\n\n- [ ] Backup",
  ],
  ["- [ ] Deploy", "- [ ] Deploy to staging\n- [ ] Deploy"],
  ["- [ ] Deploy\n- [ ] Backup", "- [ ] Backup\n- [ ] Deploy"],
])("keeps ticks on replacement items private (%s)", (published, draft) => {
  const after = draft.replace(/\[ \](?=[^\n]+$)/, "[x]");
  expect(publishChecks(published, draft, after)).toBeUndefined();
  expect(publishChecks(published, published, after)).toBeUndefined();
});

it("keeps a reset under a renamed heading private", () => {
  const published = "# Week 1\n\n- [x] Backup";
  const draft = published.replace("1", "2");
  expect(
    publishChecks(published, draft, draft.replace("[x]", "[ ]")),
  ).toBeUndefined();
});

it("ticks the same label in the right section only", () => {
  const published = "# First\n\n- [ ] Backup\n\n# Second\n\n- [ ] Backup";
  const next = published.replace("[ ]", "[x]");
  expect(publishChecks(published, published, next)).toBe(next);
});

it("never pairs an example in code with a task inside a quote", () => {
  const published = "~~~\n- [ ] Backup\n~~~\n\n> - [ ] Deploy";
  expect(
    publishChecks(published, "- [ ] Backup", "- [x] Backup"),
  ).toBeUndefined();
});
