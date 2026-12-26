import { expect, it } from "vitest";
import { additions, afterDiscard } from "./recovery";

it("recovers typing after a downgrade without retaining unrelated draft text", () => {
  const old = "First paragraph.\n\nOther editor's notes.";
  expect(additions(old, old.replace("First", "First new"))).toContain("new");
  expect(additions(old, `${old}\n\nMore notes.`)).toBe("More notes.");
  expect(additions(old, "")).toBe("");
  expect(additions("Private", "PrivateX")).toBe("X");
  expect(additions("Private", "PriXYvate")).toBe("XY");
  expect(additions("Private", "Private  ")).toBe("  ");
});

it("keeps a new suffix without resurrecting the discarded text", () => {
  const old = "First earlier\n\nMine";
  const live = "First\n\nPublished\n";
  expect(afterDiscard(old, "First earlier later\n\nMine", live)).toBe(
    "First later\n\nPublished\n",
  );
  expect(afterDiscard(old, "Replacement\n\nMine", live)).toBeNull();
  expect(afterDiscard(old, "First earlier\n\nMine too", live)).toBeNull();
  expect(afterDiscard("First. old ", "First. old new", "First.")).toBe(
    "First. new",
  );
  expect(afterDiscard("First", "Firsts", "First")).toBe("Firsts");
});
