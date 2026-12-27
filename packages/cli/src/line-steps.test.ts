import { expect, it } from "vitest";
import { claudeSteps, codexSteps } from "./line-steps.ts";

function spoken(text: string) {
  return codexSteps({
    type: "item.completed",
    item: { type: "agent_message", text },
  })[0]?.text;
}

it("keeps prose intact and hides credentials in speech", () => {
  expect(spoken("Token: a basic word. The password: field is here.")).toBe(
    "Token: a basic word. The password: field is here.",
  );
  expect(spoken("Visit https://u:p@example.invalid with sk-example")).toBe(
    "Visit https://***@example.invalid with ***",
  );
  expect(spoken("Key -----BEGIN PRIVATE KEY----- sample")).toBe("Key ***");
});

it("still masks assignments in tool previews", () => {
  for (const [name, input] of [
    ["Bash", { command: "token=sample" }],
    ["WebSearch", { query: "token: sample" }],
    ["WebFetch", { url: "https://example.invalid/?token=sample" }],
  ]) {
    const steps = claudeSteps({
      type: "assistant",
      message: { content: [{ type: "tool_use", name, input }] },
    });
    expect(steps[0].text).toContain("***");
  }
});
