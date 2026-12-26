import { expect, it } from "vitest";
import { additions } from "./recovery";

it("recovers typing after a downgrade without retaining unrelated draft text", () => {
  const old = "First paragraph.\n\nOther editor's notes.";
  expect(additions(old, old.replace("First", "First new"))).toContain("new");
  expect(additions(old, `${old}\n\nMore notes.`)).toBe("More notes.");
  expect(additions(old, "")).toBe("");
});
