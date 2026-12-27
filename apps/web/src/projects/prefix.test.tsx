import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { LanguageProvider } from "../i18n";
import { opKey } from "../lib/api";
import type { Project } from "../tasks/model";
import { prefixProblem, usePrefixSetting } from "./PrefixSetting";

it("checks the server alphabet and length without requiring a prefix", () => {
  for (const text of ["", "ab", "H012345678"])
    expect(prefixProblem(text)).toBeUndefined();
  expect(prefixProblem("H")).toBe("taskPrefix.short");
  for (const text of ["1a", "h!", "abcdefghijk"])
    expect(prefixProblem(text)).toBe("taskPrefix.invalid");
});

function Field({
  prefix,
  inherited,
}: {
  prefix: string | null;
  inherited?: string;
}) {
  return usePrefixSetting("Home", undefined, {
    slug: "home",
    prefix,
    effectivePrefix: inherited,
  } as Project).control;
}

function render(prefix: string | null, inherited?: string, changes = 0) {
  const client = new QueryClient();
  client.setQueryData(
    opKey("project.prefix", { name: "Home", slug: "home", prefix }),
    {
      suggested: "HOME2",
      prefix,
      changes,
      available: prefix !== "TAKEN",
    },
  );
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <LanguageProvider language="en">
        <Field prefix={prefix} inherited={inherited} />
      </LanguageProvider>
    </QueryClientProvider>,
  );
}

it("offers the suggestion without overriding inheritance", () => {
  const result = render(null, "PARK");
  expect(result).toContain("Inherits PARK");
  expect(result).toContain("Use HOME2");
  expect(result).toContain('value=""');
  expect(render(null)).toContain("Z numbers");
  expect(render("HOME")).toContain("Remove");
  expect(render("TAKEN")).toContain("This prefix is taken.");
});

it("does not invent a range when a project has reserved numbers", () => {
  const result = render("HOME", undefined, 3);
  expect(result).toContain("3 tasks will use HOME.");
  expect(result).not.toContain("HOME-1");
});
