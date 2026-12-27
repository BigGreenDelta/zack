import { expect, it } from "vitest";
import { wikiRequest } from "../src/ai/memory.ts";
import { validate } from "../src/chores/validate.ts";

const page = {
  slug: "red",
  title: "Red",
  standMd: null,
  agentNotes: null,
  bodyMd: "",
};
const { request } = wikiRequest("merge_proposal", {
  primary: page,
  secondary: page,
  standMaxChars: 350,
});
const answer = { standMd: "Red.", reason: "Both describe red." };
const check = (value: unknown) =>
  validate("merge_proposal", request, JSON.stringify(value));

it("spells out the effective limits and unwraps only complete answers", () => {
  expect(request.system).toContain("350 characters");
  expect(request.system).toContain("300 characters");
  for (const value of [
    answer,
    JSON.stringify(answer),
    { structured_output: answer },
    `\`\`\`json\n${JSON.stringify(answer)}\n\`\`\``,
  ])
    expect(check(value)).toEqual({ kind: "wiki", value: answer });
  expect(check({ ...answer, confidential: true })).toMatch(/extra fields/);
  expect(check({ ...answer, confidential: true })).not.toContain(
    "confidential",
  );
  expect(check({ standMd: null, reason: answer.reason })).toMatchObject({
    kind: "wiki",
  });
});

it("checks complete and broken fences without backtracking over blanks", () => {
  const blanks = " ".repeat(8_000);
  const json = JSON.stringify(answer);
  const start = performance.now();
  for (const tag of ["", "JSON"]) {
    const prefix = `\`\`\`${tag}${blanks}`;
    expect(validate("merge_proposal", request, `${prefix}x`)).toMatch(/JSON/);
    expect(
      validate("merge_proposal", request, `${prefix}${json}${blanks}\`\`\``),
    ).toEqual({ kind: "wiki", value: answer });
  }
  expect(performance.now() - start).toBeLessThan(1000);
});

it("drops an oversized personal task body before checking sentences", () => {
  const task = {
    title: "Read",
    evidence: "Read",
    body: `${"!".repeat(80_000)}x`,
  };
  const text = JSON.stringify({ tasks: [task], timeline: [] });
  const start = performance.now();
  expect(validate("personal", request, text)).toMatchObject({
    value: { tasks: [{ body: null }] },
  });
  expect(performance.now() - start).toBeLessThan(1000);
});

it("only shortens a slightly long explanation at a sentence boundary", () => {
  const reason = `Both pages agree. ${"More ".repeat(60)}`;
  expect(check({ ...answer, reason })).toMatchObject({
    value: { reason: "Both pages agree." },
  });
  expect(check({ ...answer, reason: "x".repeat(301) })).toMatch(/reason.*300/);
  expect(check({ ...answer, reason: reason.repeat(2) })).toMatch(/reason.*300/);
  expect(check({ ...answer, standMd: reason.repeat(2) })).toMatch(
    /standMd.*350/,
  );
  expect(check({ ...answer, standMd: "" })).toMatch(/standMd.*1/);
  expect(check({ ...answer, reason: "\0" })).toMatch(/reason.*NUL/);
  expect(check({ ...answer, standMd: "🚲" })).toMatchObject({ kind: "wiki" });
  expect(check({ ...answer, standMd: "x".repeat(4001) })).toMatch(
    /standMd.*350/,
  );
  expect(check({ ...answer, reason: "\\u0000" })).toMatchObject({
    kind: "wiki",
  });
});

it("identifies the citation rule and never repeats untrusted content", () => {
  const input = {
    ...request,
    data: JSON.stringify({
      standMd: "Red",
      entries: [],
      sources: [{ ref: "one", content: "Blue" }],
    }),
  };
  const corrected = {
    verdict: "corrected",
    passage: "Red",
    replacement: "Blue",
    quote: "Blue",
    ref: "one",
    unsupported: null,
    reason: "New colour.",
  };
  for (const field of ["passage", "quote", "ref"]) {
    const note = validate(
      "fact_check",
      input,
      JSON.stringify({ ...corrected, [field]: "private" }),
    );
    expect(note).toContain(field);
    expect(note).not.toContain("private");
  }
  expect(
    validate(
      "stand_refresh",
      input,
      JSON.stringify({ ...answer, standSources: ["private"] }),
    ),
  ).toMatch(/standSources.*entries/);
  expect(
    validate(
      "personal",
      input,
      JSON.stringify({ tasks: [{ title: "private" }], timeline: [] }),
    ),
  ).toMatch(/tasks.0.evidence.*string/);
});
