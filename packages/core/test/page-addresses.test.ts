import { expect, it } from "vitest";
import { workspaceUrl } from "../src/ops/fields.ts";

it("hands out page links with English addresses", () => {
  const origin = "https://zack.example.test";
  expect(workspaceUrl({ origin }, "/projekte/kiln")).toBe(
    `${origin}/projects/kiln`,
  );
  expect(workspaceUrl({ origin }, "/wiki/fuer-agenten")).toBe(
    `${origin}/wiki/fuer-agenten`,
  );
  expect(workspaceUrl({ origin }, "/?t=12")).toBe(`${origin}/?t=12`);
  expect(workspaceUrl({}, "/ideen/I-3")).toBe("/ideas/I-3");
});
