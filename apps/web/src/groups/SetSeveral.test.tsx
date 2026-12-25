import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { LanguageProvider } from "../i18n";
import { type Overview, projectRows, sideEffects } from "./model";
import { SeveralBody } from "./SetSeveral";

it("says who loses a project and which subprojects stop following", () => {
  const project = (
    slug: string,
    name: string,
    parent: string | null = null,
  ) => ({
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
      { id: "1", name: "Design", members: ["lea"], projects: [] },
      {
        id: "2",
        name: "Management",
        members: ["mara"],
        projects: [{ slug: "budget", level: "edit" }],
      },
    ],
    projects: [
      project("garden", "Garden"),
      project("pond", "Pond", "garden"),
      project("budget", "Budget"),
      project("salaries", "Salaries", "budget"),
    ],
  };
  const [group] = overview.groups;
  const picked = projectRows(overview).filter(({ slug }) =>
    ["garden", "salaries"].includes(slug),
  );
  const html = renderToStaticMarkup(
    <LanguageProvider language="en">
      <SeveralBody
        question={{
          ...sideEffects(overview, group, picked, "view"),
          count: 2,
          level: "view",
        }}
        group={group}
        overview={overview}
        answer={() => {}}
      />
    </LanguageProvider>,
  );
  expect(html).toContain("Then only Design and workspace owners will");
  expect(html).toContain("They lose access: Mara<");
  expect(html).toContain("Garden");
  expect(html).toContain("Pond");
  expect(html).toContain("The other groups keep what they have there now");
  expect(html).toContain("followed Budget");
  expect(html).toContain("Set to View");
});
