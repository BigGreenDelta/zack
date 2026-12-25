import { expect, it } from "vitest";
import { guardAgentPage } from "../src/agent-page.ts";
import { workspaceUrl } from "../src/ops/fields.ts";

it("hands out page links with English addresses", () => {
  const origin = "https://zack.example.test";
  expect(workspaceUrl({ origin }, "/projekte/kiln")).toBe(
    `${origin}/projects/kiln`,
  );
  expect(workspaceUrl({ origin }, "/wiki/fuer-agenten")).toBe(
    `${origin}/wiki/for-agents`,
  );
  expect(workspaceUrl({ origin }, "/?t=12")).toBe(`${origin}/?t=12`);
  expect(workspaceUrl({}, "/ideen/I-3")).toBe("/ideas/I-3");
});

it("lets no page take the address that leads to the page for agents", () => {
  const person = { kind: "human" };
  expect(() =>
    guardAgentPage(person, { slug: "for-agents" }, "create"),
  ).toThrow("leads to the team's page for agents");
  expect(() =>
    guardAgentPage(person, { slug: "kiln" }, { slug: "for-agents" }),
  ).toThrow("leads to the team's page for agents");
  expect(() =>
    guardAgentPage(person, { slug: "kiln" }, "create"),
  ).not.toThrow();
});
