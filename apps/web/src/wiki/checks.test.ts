import { expect, it } from "vitest";
import { publishChecks } from "./checks";

it("keeps ticks private when the preceding paragraph or list changes", () => {
  const live = "Original\n\n* [ ] Water\n* [x] Feed";
  const before = "Unpublished\n\n- [ ] Water\n- [x] Feed";
  const after = "More edits\n\n- [x] Water\n- [ ] Feed\n- [x] New";
  expect(publishChecks(live, before, after)).toBeUndefined();
  expect(
    publishChecks(live, live, `${live.replace("[ ]", "[x]")}\n* [ ] New`),
  ).toBeUndefined();
});

it("leaves ambiguous ticks, code samples and draft-only items private", () => {
  for (const text of [
    "Plan\n\n- [ ] Same\n\nPlan\n\n- [ ] Same",
    "~~~\n- [ ] Example\n~~~",
  ]) {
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

it.each(["Week 1:", "**Week 1**", "Week 1", "Any paragraph."])(
  "keeps resets private after changing %s",
  (label) => {
    const live = `${label}\n\n- [x] Backup\n- [x] Deploy`;
    const draft = live.replace(label, "Week 2");
    const after = draft.replace("[x]", "[ ]");
    expect(publishChecks(live, draft, after)).toBeUndefined();
    expect(publishChecks(live, live, after)).toBeUndefined();
  },
);

it("requires a unique pair on each side even when the ticks differ", () => {
  const live = "Plan\n\n- [ ] Backup";
  const checked = live.replace("[ ]", "[x]");
  const twice = `${live}\n\n${checked}`;
  expect(publishChecks(twice, live, checked)).toBeUndefined();
  expect(publishChecks(live, twice, checked)).toBeUndefined();
  expect(publishChecks(live, live, twice)).toBeUndefined();
});

it("uses position within one unchanged list when labels repeat", () => {
  const live = "- [ ] Same\n- [ ] Same";
  const next = "- [ ] Same\n- [x] Same";
  expect(publishChecks(live, live, next)).toBe(next);
});

it.each([
  ["", "Do these in order."],
  ["# Schedule\n\n", "---"],
])(
  "keeps resets private after a distant label change (%s, %s)",
  (heading, gap) => {
    const live = `${heading}Week 1:\n\n${gap}\n\n- [x] Backup`;
    const draft = live.replace("Week 1", "Week 2");
    const after = draft.replace("[x]", "[ ]");
    expect(publishChecks(live, draft, after)).toBeUndefined();
    expect(publishChecks(live, live, after)).toBeUndefined();
    expect(
      publishChecks(live, draft, live.replace("[x]", "[ ]")),
    ).toBeUndefined();
  },
);

it("locates a unique list after edits in another section without leaking them", () => {
  const live = "Intro\n\n# Garden\n\nPlan\n\n* [ ] Water\n* [x] Feed";
  const draft =
    "Other\n\n- [ ] Extra\n\n# Garden\n\nPlan\n\n- [ ] Water\n- [x] Feed";
  const after = draft
    .replace("[ ] Water", "[x] Water")
    .replace("[x] Feed", "[ ] Feed");
  expect(publishChecks(live, draft, after)).toBe(
    "Intro\n\n# Garden\n\nPlan\n\n* [x] Water\n* [ ] Feed",
  );
});

it("checks the whole nested list and preserves an unrelated live tick", () => {
  const live = "- [x] Plan\n  - [ ] Work\n- [ ] End";
  const draft = live.replace("[x]", "[ ]");
  const after = draft.replace("[ ] Work", "[x] Work");
  expect(publishChecks(live, draft, after)).toBe(live.replace("[ ]", "[x]"));
  expect(
    publishChecks(live, draft, after.replace("End", "Done")),
  ).toBeUndefined();
});

it("never ticks a comment when a quoted task offsets the marker count", () => {
  const draft = "Plan\n\n- [ ] Backup";
  const live = `<!--\n- [ ] Example\n-->\n\n${draft}\n\n> - [ ] Other`;
  expect(
    publishChecks(live, draft, draft.replace("[ ]", "[x]")),
  ).toBeUndefined();
});

it("ticks an unchanged item after an empty task", () => {
  const live = "- [ ] \n- [ ] Backup";
  const next = "- [ ] \n- [x] Backup";
  expect(publishChecks(live, live, next)).toBe(next);
});
