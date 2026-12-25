import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { LanguageProvider } from "../i18n";
import { type Choice, type Overview, projectRows, sideEffects } from "./model";
import { QuestionBody } from "./SetLevels";

const project = (slug: string, name: string, parent: string | null = null) => ({
  slug,
  name,
  parent,
  archived: false,
});
const person = (handle: string, name: string, owner = false) => ({
  handle,
  name,
  owner,
  disabled: false,
});
const overview: Overview = {
  enforced: true,
  people: [
    person("toni", "Toni", true),
    person("lea", "Lea"),
    person("mara", "Mara"),
  ],
  groups: [
    {
      id: "0",
      name: "Everyone",
      builtIn: true,
      members: ["toni", "lea", "mara"],
      projects: [{ slug: "garden", level: "view" }],
    },
    {
      id: "1",
      name: "Design",
      builtIn: false,
      members: ["lea"],
      projects: [{ slug: "salaries", level: "edit" }],
    },
    {
      id: "2",
      name: "Management",
      builtIn: false,
      members: ["mara"],
      projects: [{ slug: "budget", level: "admin" }],
    },
  ],
  projects: [
    project("garden", "Garden"),
    project("pond", "Pond", "garden"),
    project("budget", "Budget"),
    project("salaries", "Salaries", "budget"),
  ],
};
const ask = (name: string, slugs: string[], level: Choice) => {
  const group = overview.groups.find((one) => one.name === name);
  if (!group) throw new Error(name);
  const rows = projectRows(overview).filter(({ slug }) => slugs.includes(slug));
  return renderToStaticMarkup(
    <LanguageProvider language="en">
      <QuestionBody
        question={{
          ...sideEffects(overview, group, rows, level),
          group,
          rows,
          level,
        }}
        overview={overview}
        answer={() => {}}
      />
    </LanguageProvider>,
  );
};

it("says which subprojects stop following, and that the others keep theirs", () => {
  const html = ask("Design", ["pond", "budget"], "view");
  expect(html).toContain("The other groups keep what they have there now");
  expect(html).toContain("Pond");
  expect(html).toContain("followed Garden");
  expect(html).not.toContain("no longer see it");
  expect(html).toContain("Set to View");
});

it("names who loses a project that Everyone had", () => {
  expect(ask("Everyone", ["garden"], "none")).toContain(
    "They no longer see it: Lea, Mara<",
  );
});

it("names the groups that lose and get something when a subproject follows again", () => {
  const html = ask("Design", ["salaries"], "parent");
  expect(html).toContain("The levels set here go, for all groups");
  expect(html).toMatch(/lose access, or can do less.*Design/);
  expect(html).toMatch(/can do more.*Management/);
  expect(html).toContain("They no longer see it: Lea<");
  expect(html).toContain("Follow again");
});
